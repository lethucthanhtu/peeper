-- pgTAP tests for supabase/migrations/*_escrow.sql. Run with `supabase test db`.
-- Everything runs in one transaction and is rolled back.

begin;

select plan(25);

insert into auth.users (id, aud, role, email)
values ('11111111-1111-4111-8111-111111111111', 'authenticated', 'authenticated', 'a@example.test'),
       ('22222222-2222-4222-8222-222222222222', 'authenticated', 'authenticated', 'b@example.test');

-- One live session each; the JWT claims below carry these ids as `session_id`.
insert into auth.sessions (id, user_id)
values ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa', '11111111-1111-4111-8111-111111111111'),
       ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb', '22222222-2222-4222-8222-222222222222');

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
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated","session_id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"}';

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

-- A session that is missing, unknown or someone else's is refused before anything is counted.
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated"}';
select throws_ok($$ select peeper.put_escrow('\x01'::bytea, 1) $$, 'PT401', null,
    'a token without a session id cannot put escrow');
select throws_ok($$ select * from peeper.read_escrow() $$, 'PT401', null,
    'a token without a session id cannot read escrow');
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated","session_id":"cccccccc-cccc-4ccc-8ccc-cccccccccccc"}';
select throws_ok($$ select * from peeper.read_escrow() $$, 'PT401', null,
    'a session id that does not exist cannot read escrow');
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated","session_id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"}';
select throws_ok($$ select * from peeper.read_escrow() $$, 'PT401', null,
    'the session of another account cannot read escrow');

-- As B: A's row is invisible, and the table cannot be read directly.
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated","session_id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"}';
select is((select count(*) from peeper.read_escrow()), 0::bigint, 'B reads no escrow of A');
select throws_ok($$ select * from peeper_private.escrow $$, '42501', null,
    'B cannot read the table directly');

-- As A again: delete, then the read budget (four reads above for A, so sixteen more fit).
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated","session_id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"}';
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

-- The put budget is its own: spending it does not block a switch to Strict (delete).
do $$
begin
    for i in 1..18 loop
        perform peeper.put_escrow('\x05'::bytea, 3);
    end loop;
end;
$$;
select throws_ok($$ select peeper.put_escrow('\x05'::bytea, 3) $$, 'PT429', null,
    'the twenty-first escrow put in an hour is limited');
select lives_ok($$ select peeper.delete_escrow() $$, 'delete still works after put spam');

-- Sign out the other devices: the session row goes, and the token that held it stops working.
reset role;
delete from auth.sessions where id = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
set local role authenticated;
select throws_ok($$ select peeper.put_escrow('\x06'::bytea, 4) $$, 'PT401', null,
    'a revoked session cannot put escrow');
reset role;

select * from finish();

rollback;
