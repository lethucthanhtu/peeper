-- Escrow of the recovery code for "Easy" sign-in.
--
-- Adds table `peeper_private.escrow` and RPCs `put_escrow`, `read_escrow`, `delete_escrow`.
-- Compatible with `20261209000000_fix_put_records`. Clients reach the table only through the
-- RPCs below; no role gets a direct grant, and RLS with no policy denies direct access.

create table peeper_private.escrow (
    user_id uuid primary key references auth.users(id) on delete cascade,
    escrow_data bytea not null check (pg_catalog.octet_length(escrow_data) between 1 and 65536),
    -- The recovery recipient id the escrow belongs to. A device compares it with the live
    -- recovery row to see whether the escrow is stale. u32 on the client, so bigint here.
    generation bigint not null
);

alter table peeper_private.escrow enable row level security;
revoke all on table peeper_private.escrow from public, anon, authenticated;

-- Upload escrow data. Rate-limited to prevent abuse.
create function peeper.put_escrow(escrow_data bytea, generation bigint)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
begin
    -- 20 writes per hour, similar to other sensitive operations
    perform peeper_private.take_rate(uid, 'escrow_put', 20);

    insert into peeper_private.escrow (user_id, escrow_data, generation)
        values (uid, put_escrow.escrow_data, put_escrow.generation)
        on conflict (user_id) do update set
            escrow_data = excluded.escrow_data,
            generation = excluded.generation;
end;
$$;

-- Read escrow data. Rate-limited to 20 reads per hour.
create function peeper.read_escrow()
returns table (escrow_data bytea, generation bigint)
language plpgsql
volatile
security definer
set search_path = ''
as $$
declare
    uid uuid := peeper_private.require_uid();
begin
    perform peeper_private.take_rate(uid, 'escrow_read', 20);
    return query
        select e.escrow_data, e.generation from peeper_private.escrow e where e.user_id = uid;
end;
$$;

-- Delete escrow data. Rate-limited to prevent spamming deletes.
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
