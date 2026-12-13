-- pgTAP tests for supabase/migrations/*_escrow.sql. Run with `supabase test db`.
-- Everything runs in one transaction and is rolled back.

begin;

select plan(18);

insert into auth.users (id, aud, role, email)
values ('11111111-1111-4111-8111-111111111111', 'authenticated', 'authenticated', 'a@example.test'),
       ('22222222-2222-4222-8222-222222222222', 'authenticated', 'authenticated', 'b@example.test');

-- Grants: the table is closed to every client role; the RPCs are open to signed-in users only.
select ok(
    (select rowsecurity from pg_catalog.pg_tables
        where schemaname = 'peeper_private' and tablename = 'escrow'),
    'escrow has row level security on');
select is(
    (select count(*) from information_schema.role_table_grants
        where table_schema = 'peeper_private' and table_name = 'escrow'
            and grantee in ('public', 'anon', 'authenticated')),
    0::bigint,
    'no client role has a grant on escrow');
select ok(not has_function_privilege('anon', 'peeper.read_escrow()', 'execute'),
    'anon cannot read escrow');
select ok(not has_function_privilege('anon', 'peeper.put_escrow(bytea, bigint)', 'execute'),
    'anon cannot put escrow');
select ok(not has_function_privilege('anon', 'peeper.delete_escrow()', 'execute'),
    'anon cannot delete escrow');
select ok(has_function_privilege('authenticated', 'peeper.read_escrow()', 'execute'),
    'authenticated can read escrow through the function');

-- As A.
set local role authenticated;
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated"}';

select is((select count(*) from peeper.read_escrow()), 0::bigint, 'a new account has no escrow');
select lives_ok($$ select peeper.put_escrow('\x0102'::bytea, 1) $$, 'A can put escrow');
select is((select generation from peeper.read_escrow()), 1::bigint, 'A reads the generation back');
select is((select escrow_data from peeper.read_escrow()), '\x0102'::bytea, 'A reads the data back');
select lives_ok($$ select peeper.put_escrow('\x0304'::bytea, 2) $$, 'A can replace escrow');
select is((select generation from peeper.read_escrow()), 2::bigint, 'the replacement wins');

select throws_ok($$ select peeper.put_escrow('\x'::bytea, 1) $$, 'PT400', null,
    'empty escrow data is refused');
select throws_ok($$ select peeper.put_escrow('\x01'::bytea, -1) $$, 'PT400', null,
    'a negative generation is refused');

-- As B: A's row is invisible, and the table cannot be read directly.
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select is((select count(*) from peeper.read_escrow()), 0::bigint, 'B reads no escrow of A');
select throws_ok($$ select * from peeper_private.escrow $$, '42501', null,
    'B cannot read the table directly');

-- As A again: delete, then the read budget (four reads above for A, so sixteen more fit).
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated"}';
select lives_ok($$ select peeper.delete_escrow() $$, 'A can delete escrow');
do $$
begin
    for i in 1..16 loop
        perform * from peeper.read_escrow();
    end loop;
end;
$$;
select throws_ok($$ select * from peeper.read_escrow() $$, 'PT429', null,
    'the twenty-first escrow read in an hour is limited');
reset role;

select * from finish();

rollback;
