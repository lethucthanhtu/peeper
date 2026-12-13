-- Escrow of the recovery code for "Easy" sign-in.
--
-- Adds table `peeper_private.escrow` and RPCs `put_escrow`, `read_escrow`, `delete_escrow`.
-- Compatible with `20261209000000_fix_put_records`. Clients reach the table only through the
-- RPCs below; no role gets a direct grant, and RLS with no policy denies direct access.
--
-- An account is in Easy mode while its row here holds a code that derives the live recovery key (the client checks this; a stale or planted row counts as Strict). The server can read the row, and
-- so can recover the account key: that is the price of one-step sign-in. Strict mode deletes it.

-- The new rate kinds. Put, read and delete each have their own budget: signing in on many
-- devices must not eat the `recovery` budget of pairing, and put spam must not block a switch
-- to Strict (delete).
alter table peeper_private.rate_events drop constraint rate_events_kind_check;
alter table peeper_private.rate_events add constraint rate_events_kind_check
    check (kind in ('pair', 'recovery', 'commit', 'records', 'record_bytes',
                    'escrow_read', 'escrow_write', 'escrow_delete'));

create table peeper_private.escrow (
    user_id uuid primary key references auth.users(id) on delete cascade,
    -- A recovery code in text form is a few dozen bytes; the cap only bounds a bad client.
    escrow_data bytea not null check (pg_catalog.octet_length(escrow_data) between 1 and 1024),
    -- The recovery recipient id the escrow belongs to. A device compares it with the live
    -- recovery row to see whether the escrow is stale. u32 on the client, so bigint here.
    generation bigint not null check (generation between 0 and 4294967295)
);

alter table peeper_private.escrow enable row level security;
revoke all on table peeper_private.escrow from public, anon, authenticated;

-- A call must come from a live session, not just an unexpired access token. Signing out other
-- devices (Remove device in Easy mode) deletes their `auth.sessions` rows, so a removed device
-- cannot read the new code with the access token it still holds (up to an hour old). Only the
-- read and the put are guarded: delete only ever lowers what the server can read.
create function peeper_private.require_live_session(uid uuid)
returns void
language plpgsql
stable
security definer
set search_path = ''
as $$
declare
    sid uuid;
begin
    begin
        sid := (auth.jwt() ->> 'session_id')::uuid;
    exception when invalid_text_representation then
        sid := null;
    end;
    if sid is null or not exists (
        select 1 from auth.sessions s where s.id = sid and s.user_id = uid
    ) then
        raise exception 'session ended' using errcode = 'PT401';
    end if;
end;
$$;
revoke all on function peeper_private.require_live_session(uuid) from public, anon, authenticated;

-- Upload escrow data (insert or replace). 20 writes per account per hour.
create function peeper.put_escrow(escrow_data bytea, generation bigint)
returns void
language plpgsql
security definer
set search_path = ''
as $$
#variable_conflict use_column
declare
    uid uuid := peeper_private.require_uid();
begin
    -- Shape first, rate second: a refused call is not counted (see take_rate).
    if put_escrow.escrow_data is null or put_escrow.generation is null
        or pg_catalog.octet_length(put_escrow.escrow_data) not between 1 and 1024
        or put_escrow.generation not between 0 and 4294967295 then
        raise exception 'bad request' using errcode = 'PT400';
    end if;
    perform peeper_private.require_live_session(uid);
    perform peeper_private.take_rate(uid, 'escrow_write', 20);

    insert into peeper_private.escrow (user_id, escrow_data, generation)
        values (uid, put_escrow.escrow_data, put_escrow.generation)
        on conflict (user_id) do update set
            escrow_data = excluded.escrow_data,
            generation = excluded.generation;
end;
$$;

-- Read the account's escrow: one row, or none in Strict mode. 20 reads per account per hour,
-- like read_recovery. The cap bounds abuse and noise; it is not what protects the code (the
-- server holds it in the clear, that is Easy mode). The live-session check is what cuts off a
-- removed device.
create function peeper.read_escrow()
returns table (escrow_data bytea, generation bigint)
language plpgsql
volatile
security definer
set search_path = ''
as $$
#variable_conflict use_column
declare
    uid uuid := peeper_private.require_uid();
begin
    perform peeper_private.require_live_session(uid);
    perform peeper_private.take_rate(uid, 'escrow_read', 20);
    return query
        select e.escrow_data, e.generation from peeper_private.escrow e where e.user_id = uid;
end;
$$;

-- Delete the account's escrow (Strict mode). Own budget: idempotent, and it must stay possible
-- after put spam.
create function peeper.delete_escrow()
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
begin
    perform peeper_private.take_rate(uid, 'escrow_delete', 20);
    delete from peeper_private.escrow where user_id = uid;
end;
$$;

revoke all on function peeper.put_escrow(bytea, bigint) from public, anon;
revoke all on function peeper.read_escrow() from public, anon;
revoke all on function peeper.delete_escrow() from public, anon;

grant execute on function peeper.put_escrow(bytea, bigint) to authenticated;
grant execute on function peeper.read_escrow() to authenticated;
grant execute on function peeper.delete_escrow() to authenticated;
