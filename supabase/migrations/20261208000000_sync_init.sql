-- Peeper account and end-to-end encrypted sync (ADR-0051), first schema.
--
-- The server only holds public keys, pairing commitments, wrapped (encrypted) key bundles and
-- encrypted record envelopes. It is trusted for availability and for the device list, never for
-- the confidentiality or integrity of keys.
--
-- Rules:
-- * Row level security is on for every table; a row belongs to `user_id = auth.uid()`. It is
--   enabled, not forced: the table owner (the migration role, `postgres`) bypasses it, and that
--   is on purpose. Clients never act as the owner; the only writes are the SECURITY DEFINER
--   functions below, which run as the owner and scope every statement to `auth.uid()` themselves.
--   Forcing RLS would only make those functions need write policies that clients must not get.
-- * `authenticated` can only SELECT its own rows. Every write goes through a SECURITY DEFINER
--   function below with an empty, pinned search_path that acts only on `auth.uid()`.
-- * `anon` gets nothing here. Supabase Auth needs no grant from this schema.
-- * Devices, wraps and recovery change only through `peeper.commit`, which locks
--   `account_epoch`, checks the expected epoch, applies everything in one transaction and bumps
--   the epoch.
-- * Errors use PostgREST's PTxyz codes so the HTTP status is xyz:
--   PT404 not found, PT409 conflict, PT429 rate limited, PT401 not signed in, PT400 bad input,
--   PT413 the account's record quota is full.
--
-- The contract is the same as `camdeck_sync::memory::MemoryDirectory`; see docs/sync-backend.md.
--
-- Schemas: this Supabase project may be shared with other apps. This migration creates and
-- touches only two schemas, `peeper` (tables, policies and the client-facing functions) and
-- `peeper_private` (rate-limit log and helpers). It creates, alters, grants or revokes nothing in
-- `public`, `auth`, `storage` or any other schema; it only reads `auth.users` (foreign keys) and
-- calls `auth.uid()`. After applying it, add `peeper` to "Exposed schemas" (Project Settings >
-- Data API) or PostgREST answers PGRST106 (HTTP 406); clients then select it with the
-- `Accept-Profile` / `Content-Profile: peeper` headers. The migration role must be allowed to
-- create schemas.

-- ---------------------------------------------------------------------------------------------
-- Private schema: rate-limit log and helpers. Not exposed through PostgREST.
-- ---------------------------------------------------------------------------------------------

create schema if not exists peeper_private;
-- Nobody but the owner uses this schema directly; the SECURITY DEFINER functions of `peeper` run
-- as the owner and reach it that way.
revoke all on schema peeper_private from public, anon, authenticated;

create table peeper_private.rate_events (
    user_id uuid not null references auth.users (id) on delete cascade,
    kind text not null check (kind in ('pair', 'recovery', 'commit', 'records')),
    at timestamptz not null default now()
);
create index rate_events_user_kind_at on peeper_private.rate_events (user_id, kind, at);
alter table peeper_private.rate_events enable row level security;
revoke all on table peeper_private.rate_events from public, anon, authenticated;

-- Records one event of `kind` for `uid` unless `max_per_hour` already happened in the last hour,
-- in which case it raises PT429. Old events of the user are pruned on the way.
create function peeper_private.take_rate(uid uuid, kind text, max_per_hour integer)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
    used integer;
begin
    -- Serialise concurrent calls of the same user so the count cannot be raced past.
    perform pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended(uid::text || '/' || kind, 0));
    delete from peeper_private.rate_events e
        where e.user_id = uid and e.at < pg_catalog.now() - interval '1 hour';
    select pg_catalog.count(*) into used
        from peeper_private.rate_events e
        where e.user_id = uid and e.kind = take_rate.kind;
    if used >= max_per_hour then
        raise exception 'rate limited' using errcode = 'PT429';
    end if;
    insert into peeper_private.rate_events (user_id, kind) values (uid, take_rate.kind);
end;
$$;
revoke all on function peeper_private.take_rate(uuid, text, integer) from public, anon, authenticated;

-- The signed-in user, or PT401.
create function peeper_private.require_uid()
returns uuid
language plpgsql
stable
security definer
set search_path = ''
as $$
declare
    uid uuid := auth.uid();
begin
    if uid is null then
        raise exception 'not signed in' using errcode = 'PT401';
    end if;
    return uid;
end;
$$;
revoke all on function peeper_private.require_uid() from public, anon, authenticated;

-- Decodes PostgREST's bytea text form "\x<hex>" from a JSON string, or raises PT400.
create function peeper_private.json_bytea(value jsonb, field text)
returns bytea
language plpgsql
immutable
security definer
set search_path = ''
as $$
declare
    s text;
begin
    if value is null or pg_catalog.jsonb_typeof(value) <> 'string' then
        raise exception 'bad %', field using errcode = 'PT400';
    end if;
    s := value #>> '{}';
    if s !~ '^\\x([0-9a-fA-F]{2})*$' then
        raise exception 'bad %', field using errcode = 'PT400';
    end if;
    return pg_catalog.decode(pg_catalog.substr(s, 3), 'hex');
end;
$$;
revoke all on function peeper_private.json_bytea(jsonb, text) from public, anon, authenticated;

-- Reads a UUID from a JSON string, or raises PT400.
create function peeper_private.json_uuid(value jsonb, field text)
returns uuid
language plpgsql
immutable
security definer
set search_path = ''
as $$
begin
    if value is null or pg_catalog.jsonb_typeof(value) <> 'string' then
        raise exception 'bad %', field using errcode = 'PT400';
    end if;
    return (value #>> '{}')::uuid;
exception
    when invalid_text_representation then
        raise exception 'bad %', field using errcode = 'PT400';
end;
$$;
revoke all on function peeper_private.json_uuid(jsonb, text) from public, anon, authenticated;

-- ---------------------------------------------------------------------------------------------
-- Tables (shape from the ADR-0051 sketch, with size limits).
-- ---------------------------------------------------------------------------------------------

create schema if not exists peeper;
-- Only signed-in users reach this schema; anon gets nothing. No default privileges are changed.
revoke all on schema peeper from public, anon;
grant usage on schema peeper to authenticated;

create table peeper.devices (
    user_id uuid not null references auth.users (id) on delete cascade,
    device_id uuid not null,
    name text not null check (pg_catalog.char_length(name) between 1 and 128),
    public_key bytea not null check (pg_catalog.octet_length(public_key) = 32),
    created_at timestamptz not null default now(),
    primary key (user_id, device_id)
);

create table peeper.approval_requests (
    user_id uuid not null references auth.users (id) on delete cascade,
    device_id uuid not null,
    name text not null check (pg_catalog.char_length(name) between 1 and 128),
    public_key bytea not null check (pg_catalog.octet_length(public_key) = 32),
    -- SHA-256 commitment of the new device's nonce.
    commitment bytea not null check (pg_catalog.octet_length(commitment) = 32),
    -- The approver's answer; set once.
    approver_id uuid,
    approver_key bytea check (pg_catalog.octet_length(approver_key) = 32),
    approver_nonce bytea check (pg_catalog.octet_length(approver_nonce) = 16),
    -- The new device's nonce; set once, only after the answer.
    revealed_nonce bytea check (pg_catalog.octet_length(revealed_nonce) = 16),
    created_at timestamptz not null default now(),
    expires_at timestamptz not null default now() + interval '10 minutes',
    primary key (user_id, device_id),
    check ((approver_id is null) = (approver_key is null)
        and (approver_id is null) = (approver_nonce is null)),
    check (revealed_nonce is null or approver_id is not null)
);

create table peeper.account_epoch (
    user_id uuid primary key references auth.users (id) on delete cascade,
    epoch bigint not null default 0 check (epoch >= 0)
);

create table peeper.wrapped_keyrings (
    user_id uuid not null references auth.users (id) on delete cascade,
    device_id uuid not null,
    -- The epoch is inside the wrap.
    wrapped bytea not null check (pg_catalog.octet_length(wrapped) between 1 and 65536),
    primary key (user_id, device_id),
    -- A wrap belongs to a listed device and goes with it.
    foreign key (user_id, device_id) references peeper.devices (user_id, device_id)
        on delete cascade
);

create table peeper.recovery (
    user_id uuid primary key references auth.users (id) on delete cascade,
    recipient bytea not null check (pg_catalog.octet_length(recipient) between 1 and 1024),
    wrapped bytea not null check (pg_catalog.octet_length(wrapped) between 1 and 65536)
);

create table peeper.records (
    user_id uuid not null references auth.users (id) on delete cascade,
    record_id uuid not null,
    kind text not null check (pg_catalog.char_length(kind) between 1 and 64),
    hlc text not null check (pg_catalog.char_length(hlc) between 1 and 64),
    deleted boolean not null default false,
    envelope bytea check (pg_catalog.octet_length(envelope) <= 262144),
    check (deleted or envelope is not null),
    primary key (user_id, record_id)
);

-- ---------------------------------------------------------------------------------------------
-- Row level security and grants. Supabase may hand out table privileges to anon and
-- authenticated by default, so take it all back and grant SELECT only.
-- ---------------------------------------------------------------------------------------------

alter table peeper.devices enable row level security;
alter table peeper.approval_requests enable row level security;
alter table peeper.account_epoch enable row level security;
alter table peeper.wrapped_keyrings enable row level security;
alter table peeper.recovery enable row level security;
alter table peeper.records enable row level security;

revoke all on table peeper.devices, peeper.approval_requests, peeper.account_epoch,
    peeper.wrapped_keyrings, peeper.recovery, peeper.records
    from public, anon, authenticated;

grant select on table peeper.devices, peeper.approval_requests, peeper.account_epoch,
    peeper.wrapped_keyrings, peeper.records
    to authenticated;
-- peeper.recovery is not selectable: it is read only through the rate-limited read_recovery().

create policy devices_own on peeper.devices
    for select to authenticated
    using (user_id = (select auth.uid()));

-- Expired requests are not listed.
create policy approval_requests_own_live on peeper.approval_requests
    for select to authenticated
    using (user_id = (select auth.uid()) and expires_at > now());

create policy account_epoch_own on peeper.account_epoch
    for select to authenticated
    using (user_id = (select auth.uid()));

create policy wrapped_keyrings_own on peeper.wrapped_keyrings
    for select to authenticated
    using (user_id = (select auth.uid()));

-- No policy for authenticated: with RLS on and no grant, nothing reaches the table directly.
create policy recovery_none on peeper.recovery
    for select to authenticated
    using (false);

create policy records_own on peeper.records
    for select to authenticated
    using (user_id = (select auth.uid()));

-- ---------------------------------------------------------------------------------------------
-- commit: the only write path for devices, wraps and recovery.
--
--   expected_epoch  the epoch the caller read; PT409 when it moved
--   add             {"device_id","name","public_key"} or null: insert or replace the device and
--                   clear its pairing request
--   remove          device id or null: delete the device, its wrap and its pairing request;
--                   PT404 when there is no such device
--   wraps           [{"device_id","wrapped"}]: each replaces that device's wrap; PT404 when the
--                   device is not listed after `remove` and `add`
--   recovery        {"recipient","wrapped"} or null: replace the recovery recipient and wrap
--
-- Returns the new epoch. All or nothing.
-- ---------------------------------------------------------------------------------------------

create function peeper."commit"(
    expected_epoch bigint,
    add jsonb default null,
    remove uuid default null,
    wraps jsonb default '[]'::jsonb,
    recovery jsonb default null
)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
    current_epoch bigint;
    add_id uuid;
    wrap jsonb;
    wrap_id uuid;
    -- Directory writes per user per hour. Normal use is a handful (setup, approvals, removals,
    -- new recovery codes); the cap only stops a runaway or hostile client.
    max_commits_per_hour constant integer := 60;
begin
    perform peeper_private.take_rate(uid, 'commit', max_commits_per_hour);
    if expected_epoch is null or expected_epoch < 0 then
        raise exception 'bad expected_epoch' using errcode = 'PT400';
    end if;
    if wraps is null then
        wraps := '[]'::jsonb;
    end if;
    if pg_catalog.jsonb_typeof(wraps) <> 'array' or pg_catalog.jsonb_array_length(wraps) > 64 then
        raise exception 'bad wraps' using errcode = 'PT400';
    end if;
    if add is not null and pg_catalog.jsonb_typeof(add) = 'null' then
        add := null;
    end if;
    if recovery is not null and pg_catalog.jsonb_typeof(recovery) = 'null' then
        recovery := null;
    end if;

    insert into peeper.account_epoch (user_id, epoch) values (uid, 0)
        on conflict (user_id) do nothing;
    select e.epoch into current_epoch
        from peeper.account_epoch e
        where e.user_id = uid
        for update;
    if current_epoch <> expected_epoch then
        raise exception 'epoch moved' using errcode = 'PT409';
    end if;

    if remove is not null then
        delete from peeper.devices d where d.user_id = uid and d.device_id = remove;
        if not found then
            raise exception 'no such device' using errcode = 'PT404';
        end if;
        delete from peeper.wrapped_keyrings w where w.user_id = uid and w.device_id = remove;
        delete from peeper.approval_requests r where r.user_id = uid and r.device_id = remove;
    end if;

    if add is not null then
        if pg_catalog.jsonb_typeof(add) <> 'object' then
            raise exception 'bad add' using errcode = 'PT400';
        end if;
        add_id := peeper_private.json_uuid(add -> 'device_id', 'add.device_id');
        if add ->> 'name' is null then
            raise exception 'bad add.name' using errcode = 'PT400';
        end if;
        delete from peeper.approval_requests r where r.user_id = uid and r.device_id = add_id;
        insert into peeper.devices (user_id, device_id, name, public_key)
            values (uid, add_id, add ->> 'name',
                    peeper_private.json_bytea(add -> 'public_key', 'add.public_key'))
            on conflict (user_id, device_id) do update
                set name = excluded.name, public_key = excluded.public_key;
    end if;

    for wrap in select * from pg_catalog.jsonb_array_elements(wraps) loop
        if pg_catalog.jsonb_typeof(wrap) <> 'object' then
            raise exception 'bad wraps' using errcode = 'PT400';
        end if;
        wrap_id := peeper_private.json_uuid(wrap -> 'device_id', 'wraps.device_id');
        -- Same rule as MemoryDirectory: a wrap needs a listed device (the foreign key would
        -- also refuse it, but as a 409 the client would retry).
        if not exists (select 1 from peeper.devices d
                       where d.user_id = uid and d.device_id = wrap_id) then
            raise exception 'no such device' using errcode = 'PT404';
        end if;
        insert into peeper.wrapped_keyrings (user_id, device_id, wrapped)
            values (uid, wrap_id, peeper_private.json_bytea(wrap -> 'wrapped', 'wraps.wrapped'))
            on conflict (user_id, device_id) do update set wrapped = excluded.wrapped;
    end loop;

    if recovery is not null then
        if pg_catalog.jsonb_typeof(recovery) <> 'object' then
            raise exception 'bad recovery' using errcode = 'PT400';
        end if;
        insert into peeper.recovery (user_id, recipient, wrapped)
            values (uid,
                    peeper_private.json_bytea(recovery -> 'recipient', 'recovery.recipient'),
                    peeper_private.json_bytea(recovery -> 'wrapped', 'recovery.wrapped'))
            on conflict (user_id) do update
                set recipient = excluded.recipient, wrapped = excluded.wrapped;
    end if;

    update peeper.account_epoch e
        set epoch = e.epoch + 1
        where e.user_id = uid
        returning e.epoch into current_epoch;
    return current_epoch;
end;
$$;

-- True when the account already has a key: any wrap or a recovery wrap exists.
create function peeper.has_account_key()
returns boolean
language plpgsql
stable
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
begin
    return exists (select 1 from peeper.wrapped_keyrings w where w.user_id = uid)
        or exists (select 1 from peeper.recovery r where r.user_id = uid);
end;
$$;

-- The recovery recipient and wrap; at most 20 reads per account per rolling hour (PT429).
create function peeper.read_recovery()
returns table (recipient bytea, wrapped bytea)
language plpgsql
volatile
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
begin
    perform peeper_private.take_rate(uid, 'recovery', 20);
    return query
        select r.recipient, r.wrapped from peeper.recovery r where r.user_id = uid;
end;
$$;

-- ---------------------------------------------------------------------------------------------
-- Pairing. A request lives 10 minutes; at most 10 requests per account per rolling hour. The
-- approver's answer and the reveal are each set once, and the reveal needs the answer first.
-- ---------------------------------------------------------------------------------------------

create function peeper.request_approval(
    device_id uuid,
    name text,
    public_key bytea,
    commitment bytea
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
#variable_conflict use_column
declare
    uid uuid := peeper_private.require_uid();
begin
    if request_approval.device_id is null or request_approval.name is null
        or request_approval.public_key is null or request_approval.commitment is null then
        raise exception 'bad request' using errcode = 'PT400';
    end if;
    perform peeper_private.take_rate(uid, 'pair', 10);
    -- Drop this account's expired requests on the way.
    delete from peeper.approval_requests r
        where r.user_id = uid and r.expires_at <= pg_catalog.now();
    insert into peeper.approval_requests
        (user_id, device_id, name, public_key, commitment, created_at, expires_at)
        values (uid, request_approval.device_id, request_approval.name,
                request_approval.public_key, request_approval.commitment,
                pg_catalog.now(), pg_catalog.now() + interval '10 minutes')
        on conflict (user_id, device_id) do update
            set name = excluded.name,
                public_key = excluded.public_key,
                commitment = excluded.commitment,
                approver_id = null,
                approver_key = null,
                approver_nonce = null,
                revealed_nonce = null,
                created_at = excluded.created_at,
                expires_at = excluded.expires_at;
end;
$$;

create function peeper.respond_pairing(
    device_id uuid,
    approver_id uuid,
    approver_key bytea,
    approver_nonce bytea
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
#variable_conflict use_column
declare
    uid uuid := peeper_private.require_uid();
    req peeper.approval_requests%rowtype;
begin
    if respond_pairing.approver_id is null or respond_pairing.approver_key is null
        or respond_pairing.approver_nonce is null then
        raise exception 'bad response' using errcode = 'PT400';
    end if;
    select * into req from peeper.approval_requests r
        where r.user_id = uid and r.device_id = respond_pairing.device_id
            and r.expires_at > pg_catalog.now()
        for update;
    if not found then
        raise exception 'no live request' using errcode = 'PT404';
    end if;
    if req.approver_id is not null then
        raise exception 'already answered' using errcode = 'PT409';
    end if;
    update peeper.approval_requests r
        set approver_id = respond_pairing.approver_id,
            approver_key = respond_pairing.approver_key,
            approver_nonce = respond_pairing.approver_nonce
        where r.user_id = uid and r.device_id = respond_pairing.device_id;
end;
$$;

create function peeper.reveal_pairing(device_id uuid, nonce bytea)
returns void
language plpgsql
security definer
set search_path = ''
as $$
#variable_conflict use_column
declare
    uid uuid := peeper_private.require_uid();
    req peeper.approval_requests%rowtype;
begin
    if reveal_pairing.nonce is null then
        raise exception 'bad nonce' using errcode = 'PT400';
    end if;
    select * into req from peeper.approval_requests r
        where r.user_id = uid and r.device_id = reveal_pairing.device_id
            and r.expires_at > pg_catalog.now()
        for update;
    if not found then
        raise exception 'no live request' using errcode = 'PT404';
    end if;
    if req.approver_id is null or req.revealed_nonce is not null then
        raise exception 'not answered or already revealed' using errcode = 'PT409';
    end if;
    update peeper.approval_requests r
        set revealed_nonce = reveal_pairing.nonce
        where r.user_id = uid and r.device_id = reveal_pairing.device_id;
end;
$$;

create function peeper.deny_pairing(device_id uuid)
returns void
language plpgsql
security definer
set search_path = ''
as $$
#variable_conflict use_column
declare
    uid uuid := peeper_private.require_uid();
    expired_at timestamptz;
begin
    delete from peeper.approval_requests r
        where r.user_id = uid and r.device_id = deny_pairing.device_id
        returning r.expires_at into expired_at;
    if expired_at is null or expired_at <= pg_catalog.now() then
        raise exception 'no live request' using errcode = 'PT404';
    end if;
end;
$$;

-- ---------------------------------------------------------------------------------------------
-- Records: encrypted envelopes. The server never reads them; `kind`, `hlc` and `deleted` are
-- plaintext so it can order and keep the newest. Reads are plain SELECT queries (pull rows with
-- `hlc > last seen`); this is the only write path.
--
--   records  [{"record_id","kind","hlc","deleted","envelope"}], at most 100 per call
--
-- A row is written only when its hlc sorts after the stored one (last writer wins; the client
-- makes hlc a fixed-width, lexicographically ordered string). Returns how many rows were
-- written; older or equal rows are skipped, not errors.
--
-- The hlc must have the ADR-0051 form `<13-digit unix ms>-<6-digit counter>-<device uuid>`
-- (lower-case hex) and its time may be at most 24 hours ahead of the server clock, the same
-- bound clients use when they adopt a remote hlc. Otherwise PT400 and nothing is written. This
-- stops a client (or a stolen session) from writing a row, a tombstone above all, that no
-- honest device could ever overwrite.
--
-- Calls are rate limited, and the account's rows and envelope bytes are capped (PT413 when a
-- call would go over; the whole call is undone). The caps are the constants below.
-- ---------------------------------------------------------------------------------------------

create function peeper.put_records(records jsonb)
returns integer
language plpgsql
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
    rec jsonb;
    written integer := 0;
    n integer;
    rec_deleted boolean;
    rec_envelope bytea;
    rec_hlc text;
    rows_held bigint;
    bytes_held bigint;
    -- Calls per user per hour: a full first upload of 100-row batches fits many times over.
    max_calls_per_hour constant integer := 600;
    -- Rows (live and tombstones) and envelope bytes one account may hold. Peeper syncs cameras
    -- and settings, a few hundred rows of a few KiB each; this leaves ample room.
    max_rows constant bigint := 10000;
    max_bytes constant bigint := 32 * 1024 * 1024;
    -- How far ahead of the server clock an hlc may be, in milliseconds (24 hours).
    max_ahead_ms constant bigint := 24 * 60 * 60 * 1000;
begin
    perform peeper_private.take_rate(uid, 'records', max_calls_per_hour);
    if records is null or pg_catalog.jsonb_typeof(records) <> 'array'
        or pg_catalog.jsonb_array_length(records) > 100 then
        raise exception 'bad records' using errcode = 'PT400';
    end if;
    for rec in select * from pg_catalog.jsonb_array_elements(records) loop
        if pg_catalog.jsonb_typeof(rec) <> 'object'
            or rec ->> 'kind' is null or rec ->> 'hlc' is null then
            raise exception 'bad record' using errcode = 'PT400';
        end if;
        rec_hlc := rec ->> 'hlc';
        if rec_hlc !~ '^[0-9]{13}-[0-9]{6}-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' then
            raise exception 'bad record.hlc' using errcode = 'PT400';
        end if;
        if pg_catalog.left(rec_hlc, 13)::bigint
            > (extract(epoch from pg_catalog.now()) * 1000)::bigint + max_ahead_ms then
            raise exception 'record.hlc is too far ahead' using errcode = 'PT400';
        end if;
        rec_deleted := coalesce((rec ->> 'deleted')::boolean, false);
        if rec_deleted and (rec -> 'envelope' is null
            or pg_catalog.jsonb_typeof(rec -> 'envelope') = 'null') then
            rec_envelope := null;
        else
            rec_envelope := peeper_private.json_bytea(rec -> 'envelope', 'record.envelope');
        end if;
        insert into peeper.records as r (user_id, record_id, kind, hlc, deleted, envelope)
            values (uid, peeper_private.json_uuid(rec -> 'record_id', 'record.record_id'),
                    rec ->> 'kind', rec_hlc, rec_deleted, rec_envelope)
            on conflict (user_id, record_id) do update
                set kind = excluded.kind, hlc = excluded.hlc,
                    deleted = excluded.deleted, envelope = excluded.envelope
                where excluded.hlc > r.hlc;
        get diagnostics n = row_count;
        written := written + n;
    end loop;
    select pg_catalog.count(*), coalesce(pg_catalog.sum(pg_catalog.octet_length(r.envelope)), 0)
        into rows_held, bytes_held
        from peeper.records r
        where r.user_id = uid;
    if rows_held > max_rows or bytes_held > max_bytes then
        raise exception 'record quota full' using errcode = 'PT413';
    end if;
    return written;
end;
$$;

create index records_user_hlc on peeper.records (user_id, hlc);

-- Functions: authenticated only. PostgreSQL gives EXECUTE to PUBLIC on new functions (and Supabase
-- may add anon), so take that back explicitly, on these functions only.
revoke all on function peeper."commit"(bigint, jsonb, uuid, jsonb, jsonb) from public, anon;
revoke all on function peeper.has_account_key() from public, anon;
revoke all on function peeper.read_recovery() from public, anon;
revoke all on function peeper.request_approval(uuid, text, bytea, bytea) from public, anon;
revoke all on function peeper.respond_pairing(uuid, uuid, bytea, bytea) from public, anon;
revoke all on function peeper.reveal_pairing(uuid, bytea) from public, anon;
revoke all on function peeper.deny_pairing(uuid) from public, anon;
revoke all on function peeper.put_records(jsonb) from public, anon;

grant execute on function peeper."commit"(bigint, jsonb, uuid, jsonb, jsonb) to authenticated;
grant execute on function peeper.has_account_key() to authenticated;
grant execute on function peeper.read_recovery() to authenticated;
grant execute on function peeper.request_approval(uuid, text, bytea, bytea) to authenticated;
grant execute on function peeper.respond_pairing(uuid, uuid, bytea, bytea) to authenticated;
grant execute on function peeper.reveal_pairing(uuid, bytea) to authenticated;
grant execute on function peeper.deny_pairing(uuid) to authenticated;
grant execute on function peeper.put_records(jsonb) to authenticated;
