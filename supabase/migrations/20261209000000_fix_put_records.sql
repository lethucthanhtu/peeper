-- Fixes peeper.put_records from 20261208000000_sync_init, which failed every call with 42883:
-- it called pg_catalog.greatest() (GREATEST is SQL syntax, not a function) and the
-- multi-argument pg_catalog.unnest(a, b, c) (only valid unqualified in FROM; ROWS FROM is the
-- schema-qualified form). CREATE OR REPLACE keeps the owner and the EXECUTE grants of the first
-- migration.

create or replace function peeper.put_records(records jsonb)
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
    i integer;
    rec_deleted boolean;
    rec_envelope bytea;
    rec_hlc text;
    rec_size bigint;
    ids uuid[] := '{}';
    kinds text[] := '{}';
    hlcs text[] := '{}';
    deleteds boolean[] := '{}';
    envelopes bytea[] := '{}';
    call_bytes bigint := 0;
    rows_held bigint;
    bytes_held bigint;
    rows_added bigint;
    bytes_added bigint;
    rows_after bigint;
    bytes_after bigint;
    -- Calls per user per hour: a full first upload of 100-row batches fits many times over.
    max_calls_per_hour constant integer := 600;
    -- Bytes of one envelope, of all envelopes in one call, and per user per hour (twice the
    -- account quota).
    max_envelope_bytes constant bigint := 256 * 1024;
    max_call_bytes constant bigint := 1024 * 1024;
    max_bytes_per_hour constant bigint := 64 * 1024 * 1024;
    -- Rows (live and tombstones) one account may hold. Peeper syncs cameras and settings, a few
    -- hundred rows of a few KiB each; this leaves ample room. Bytes: the account quota.
    max_rows constant bigint := 10000;
    max_bytes constant bigint := peeper_private.max_account_bytes();
    -- How far ahead of the server clock an hlc may be, in milliseconds (24 hours).
    max_ahead_ms constant bigint := 24 * 60 * 60 * 1000;
begin
    -- 1. Shape and sizes, in two passes so nothing costly runs before the whole call is known to
    -- fit. 1a reads only the JSON text: shape, hlc, and each envelope's size from the length of
    -- its hex text (every two hex digits after `\x` are one byte). 1b then decodes the hex,
    -- bounded by the 1 MiB that 1a let through. No table is read or written in step 1.
    if records is null or pg_catalog.jsonb_typeof(records) <> 'array'
        or pg_catalog.jsonb_array_length(records) > 100 then
        raise exception 'bad records' using errcode = 'PT400';
    end if;
    for rec in select * from pg_catalog.jsonb_array_elements(records) loop
        if pg_catalog.jsonb_typeof(rec) <> 'object'
            or rec ->> 'kind' is null or rec ->> 'hlc' is null
            or pg_catalog.char_length(rec ->> 'kind') not between 1 and 64 then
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
        if coalesce((rec ->> 'deleted')::boolean, false) and (rec -> 'envelope' is null
            or pg_catalog.jsonb_typeof(rec -> 'envelope') = 'null') then
            continue;
        end if;
        if pg_catalog.jsonb_typeof(rec -> 'envelope') is distinct from 'string' then
            raise exception 'bad record.envelope' using errcode = 'PT400';
        end if;
        rec_size := greatest(pg_catalog.char_length(rec ->> 'envelope') - 2, 0) / 2;
        if rec_size > max_envelope_bytes then
            raise exception 'record.envelope is too large' using errcode = 'PT413';
        end if;
        call_bytes := call_bytes + rec_size;
        if call_bytes > max_call_bytes then
            raise exception 'too many envelope bytes in one call' using errcode = 'PT413';
        end if;
    end loop;
    for rec in select * from pg_catalog.jsonb_array_elements(records) loop
        rec_deleted := coalesce((rec ->> 'deleted')::boolean, false);
        if rec_deleted and (rec -> 'envelope' is null
            or pg_catalog.jsonb_typeof(rec -> 'envelope') = 'null') then
            rec_envelope := null;
        else
            -- Refuses anything but `\x` and whole hex pairs, so the size 1a read is exact.
            rec_envelope := peeper_private.json_bytea(rec -> 'envelope', 'record.envelope');
        end if;
        ids := pg_catalog.array_append(ids,
            peeper_private.json_uuid(rec -> 'record_id', 'record.record_id'));
        kinds := pg_catalog.array_append(kinds, rec ->> 'kind');
        hlcs := pg_catalog.array_append(hlcs, rec ->> 'hlc');
        deleteds := pg_catalog.array_append(deleteds, rec_deleted);
        envelopes := pg_catalog.array_append(envelopes, rec_envelope);
    end loop;

    -- 2. Rates.
    perform peeper_private.take_rate(uid, 'records', max_calls_per_hour);
    perform peeper_private.take_rate(uid, 'record_bytes', max_bytes_per_hour, call_bytes);

    -- 3. Quota, projected from the incoming rows. Per record id only the newest incoming row can
    -- end up stored, and only when it is newer than the stored one. The quota lock serialises
    -- this with the user's other put_records and commit calls, so two of them cannot both pass
    -- the check against the same bytes held.
    perform peeper_private.lock_quota(uid);
    select pg_catalog.count(*) into rows_held from peeper.records r where r.user_id = uid;
    bytes_held := peeper_private.account_bytes(uid);
    with incoming as (
        select distinct on (u.record_id) u.record_id, u.hlc, u.envelope
            from rows from (pg_catalog.unnest(ids), pg_catalog.unnest(hlcs),
                           pg_catalog.unnest(envelopes)) as u (record_id, hlc, envelope)
            order by u.record_id, u.hlc desc
    )
    select pg_catalog.count(*) filter (where e.record_id is null),
           coalesce(pg_catalog.sum(coalesce(pg_catalog.octet_length(x.envelope), 0)
                                   - coalesce(pg_catalog.octet_length(e.envelope), 0))
                        filter (where e.record_id is null or x.hlc > e.hlc), 0)
        into rows_added, bytes_added
        from incoming x
        left join peeper.records e on e.user_id = uid and e.record_id = x.record_id;
    -- A call that does not grow the account is always taken, even at or over the cap.
    if rows_added > 0 and rows_held + rows_added > max_rows then
        raise exception 'record quota full' using errcode = 'PT413';
    end if;
    if bytes_added > 0 and bytes_held + bytes_added > max_bytes then
        raise exception 'storage quota full' using errcode = 'PT413';
    end if;

    -- 4. Write.
    for i in 1 .. pg_catalog.cardinality(ids) loop
        insert into peeper.records as r (user_id, record_id, kind, hlc, deleted, envelope)
            values (uid, ids[i], kinds[i], hlcs[i], deleteds[i], envelopes[i])
            on conflict (user_id, record_id) do update
                set kind = excluded.kind, hlc = excluded.hlc,
                    deleted = excluded.deleted, envelope = excluded.envelope
                where excluded.hlc > r.hlc;
        get diagnostics n = row_count;
        written := written + n;
    end loop;

    -- 5. Backstop: the projection above is exact for well-formed calls; this only catches a gap
    -- in it (for example two rows with the same id and hlc). It undoes the whole call.
    select pg_catalog.count(*) into rows_after from peeper.records r where r.user_id = uid;
    bytes_after := peeper_private.account_bytes(uid);
    if (rows_after > max_rows and rows_after > rows_held)
        or (bytes_after > max_bytes and bytes_after > bytes_held) then
        raise exception 'quota full' using errcode = 'PT413';
    end if;
    return written;
end;
$$;
