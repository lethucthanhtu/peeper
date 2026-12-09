-- pgTAP tests for supabase/migrations/*_sync_init.sql. Run with `supabase test db`.
-- Everything runs in one transaction and is rolled back.

begin;

select plan(104);

-- Two users. Inserted as the owner; the tests then act as each user through the JWT claims.
insert into auth.users (id, aud, role, email)
values ('11111111-1111-4111-8111-111111111111', 'authenticated', 'authenticated', 'a@example.test'),
       ('22222222-2222-4222-8222-222222222222', 'authenticated', 'authenticated', 'b@example.test');

-- ---------------------------------------------------------------------------------------------
-- Schemas, grants and RLS
-- ---------------------------------------------------------------------------------------------

select has_schema('peeper', 'the peeper schema exists');
select has_schema('peeper_private', 'the peeper_private schema exists');

select ok(not has_schema_privilege('anon', 'peeper', 'usage'),
    'anon has no usage on peeper');

select ok(has_schema_privilege('authenticated', 'peeper', 'usage'),
    'authenticated has usage on peeper');

select is(
    (select count(*) from pg_catalog.pg_proc p
        join pg_catalog.pg_namespace n on n.oid = p.pronamespace
        where n.nspname = 'public'
            and p.proname in ('commit', 'has_account_key', 'read_recovery', 'request_approval',
                              'respond_pairing', 'reveal_pairing', 'deny_pairing', 'put_records',
                              'take_rate', 'require_uid', 'json_bytea', 'json_uuid')),
    0::bigint,
    'no peeper function lives in public');

select is(
    (select count(*) from pg_catalog.pg_tables
        where schemaname = 'public'
            and tablename in ('devices', 'approval_requests', 'account_epoch', 'wrapped_keyrings',
                              'recovery', 'records', 'rate_events')),
    0::bigint,
    'no peeper table lives in public');

select is(
    (select count(*) from pg_catalog.pg_tables
        where schemaname in ('peeper', 'peeper_private') and not rowsecurity),
    0::bigint,
    'every table has row level security on');

select is(
    (select count(*) from information_schema.role_table_grants
        where grantee = 'anon' and table_schema in ('peeper', 'peeper_private')),
    0::bigint,
    'anon has no table grant');

select is(
    (select count(*) from information_schema.role_table_grants
        where grantee = 'authenticated' and table_schema in ('peeper', 'peeper_private')
            and privilege_type <> 'SELECT'),
    0::bigint,
    'authenticated can only select');

select ok(not has_table_privilege('authenticated', 'peeper.recovery', 'select'),
    'authenticated cannot select recovery directly');

select ok(not has_schema_privilege('authenticated', 'peeper_private', 'usage'),
    'authenticated has no usage on peeper_private');

select is(
    (select count(*) from pg_catalog.pg_proc p
        join pg_catalog.pg_namespace n on n.oid = p.pronamespace
        where n.nspname in ('peeper', 'peeper_private')
            and has_function_privilege('anon', p.oid, 'execute')),
    0::bigint,
    'anon can execute no function');

select is(
    (select count(*) from pg_catalog.pg_proc p
        join pg_catalog.pg_namespace n on n.oid = p.pronamespace
        where n.nspname = 'peeper_private'
            and has_function_privilege('authenticated', p.oid, 'execute')),
    0::bigint,
    'authenticated can execute no private helper');

select is(
    (select count(*) from pg_catalog.pg_proc p
        join pg_catalog.pg_namespace n on n.oid = p.pronamespace
        where n.nspname in ('peeper', 'peeper_private') and p.prosecdef
            and not coalesce(p.proconfig @> array['search_path=""'], false)),
    0::bigint,
    'every security definer function pins an empty search_path');

-- ---------------------------------------------------------------------------------------------
-- Anonymous caller
-- ---------------------------------------------------------------------------------------------

set local role anon;
set local request.jwt.claims to '{"role":"anon"}';

select throws_ok($$ select * from peeper.devices $$, '42501', null, 'anon cannot read devices');
select throws_ok($$ select peeper."commit"(0) $$, '42501', null, 'anon cannot commit');

reset role;

-- An anonymous Supabase user (anonymous sign-in) has the authenticated role but no identity.
set local role authenticated;
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated","is_anonymous":true}';

select throws_ok($$ select peeper.has_account_key() $$, 'PT401', null,
    'an anonymous user cannot read the account');
select throws_ok($$ select peeper.put_records('[]'::jsonb) $$, 'PT401', null,
    'an anonymous user cannot write records');
select throws_ok($$ select peeper."commit"(0, null, null, '[]'::jsonb, null) $$, 'PT401', null,
    'an anonymous user cannot commit');
select throws_ok($$ select * from peeper.read_recovery() $$, 'PT401', null,
    'an anonymous user cannot read the recovery wrap');
select throws_ok(
    $$ select peeper.request_approval('d0000000-0000-4000-8000-0000000000a1', 'anon',
           '\x01'::bytea, '\x01'::bytea) $$,
    'PT401', null, 'an anonymous user cannot request a pairing');
select throws_ok(
    $$ select peeper.respond_pairing('d0000000-0000-4000-8000-0000000000a1',
           'd0000000-0000-4000-8000-0000000000a2', '\x01'::bytea, '\x01'::bytea) $$,
    'PT401', null, 'an anonymous user cannot respond to a pairing');
select throws_ok(
    $$ select peeper.reveal_pairing('d0000000-0000-4000-8000-0000000000a1', '\x01'::bytea) $$,
    'PT401', null, 'an anonymous user cannot reveal a pairing nonce');
select throws_ok($$ select peeper.deny_pairing('d0000000-0000-4000-8000-0000000000a1') $$,
    'PT401', null, 'an anonymous user cannot deny a pairing');

reset role;

-- ---------------------------------------------------------------------------------------------
-- User A: commit
-- ---------------------------------------------------------------------------------------------

set local role authenticated;
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated"}';

select is(peeper.has_account_key(), false, 'a new account has no key');

select is(
    peeper."commit"(
        0,
        jsonb_build_object('device_id', 'a0000000-0000-4000-8000-000000000001', 'name', 'PC',
                           'public_key', '\x' || repeat('01', 32)),
        null,
        jsonb_build_array(jsonb_build_object('device_id', 'a0000000-0000-4000-8000-000000000001',
                                             'wrapped', '\x' || repeat('aa', 40))),
        null),
    1::bigint,
    'first commit adds a device and its wrap and returns epoch 1');

select throws_ok(
    $$ select peeper."commit"(0, null, null, '[]'::jsonb, null) $$,
    'PT409', null, 'a stale epoch is a conflict');

select is((select epoch from peeper.account_epoch), 1::bigint, 'a conflict does not bump the epoch');
select is((select count(*) from peeper.devices), 1::bigint, 'the device is listed');
select is((select count(*) from peeper.wrapped_keyrings), 1::bigint, 'the wrap is listed');
select is(peeper.has_account_key(), true, 'a wrap means the account has a key');

select throws_ok(
    $$ select peeper."commit"(1, null, 'a0000000-0000-4000-8000-0000000000ff', '[]'::jsonb, null) $$,
    'PT404', null, 'removing an unknown device is not found');
select is((select epoch from peeper.account_epoch), 1::bigint, 'a failed commit changes nothing');

select throws_ok(
    $$ select peeper."commit"(1, jsonb_build_object('device_id', 'not-a-uuid', 'name', 'X',
                                                     'public_key', '\x00'), null, '[]'::jsonb, null) $$,
    'PT400', null, 'a bad device id is refused');

select throws_ok(
    $$ select peeper."commit"(1, jsonb_build_object('device_id', 'a0000000-0000-4000-8000-000000000009',
                                                     'name', 'X', 'public_key', 'zz'),
                              null, '[]'::jsonb, null) $$,
    'PT400', null, 'a bad public key encoding is refused');

select throws_ok(
    $$ select peeper."commit"(1, null, null,
                              jsonb_build_array(jsonb_build_object(
                                  'device_id', 'a0000000-0000-4000-8000-0000000000fe',
                                  'wrapped', '\x' || repeat('aa', 40))),
                              null) $$,
    'PT404', null, 'a wrap for a device that is not listed is refused');
select is((select count(*) from peeper.wrapped_keyrings), 1::bigint,
    'the refused wrap is not stored');

select is(
    peeper."commit"(
        1,
        jsonb_build_object('device_id', 'a0000000-0000-4000-8000-000000000002', 'name', 'Laptop',
                           'public_key', '\x' || repeat('02', 32)),
        null,
        jsonb_build_array(jsonb_build_object('device_id', 'a0000000-0000-4000-8000-000000000002',
                                             'wrapped', '\x' || repeat('bb', 40))),
        jsonb_build_object('recipient', '\x' || repeat('cc', 68), 'wrapped', '\x' || repeat('dd', 40))),
    2::bigint,
    'a second device with a recovery wrap');

select throws_ok($$ insert into peeper.devices (user_id, device_id, name, public_key)
                    values ('11111111-1111-4111-8111-111111111111',
                            'a0000000-0000-4000-8000-000000000003', 'X', '\x00') $$,
    '42501', null, 'direct insert is refused');
select throws_ok($$ update peeper.account_epoch set epoch = 0 $$,
    '42501', null, 'direct update is refused');
select throws_ok($$ delete from peeper.wrapped_keyrings $$,
    '42501', null, 'direct delete is refused');
select throws_ok($$ select * from peeper.recovery $$,
    '42501', null, 'direct recovery read is refused');

select is((select count(*) from peeper.read_recovery()), 1::bigint, 'recovery reads through the function');
select is((select recipient from peeper.read_recovery()), ('\x' || repeat('cc', 68))::bytea,
    'recovery recipient round trips');

select is(
    peeper."commit"(2, null, 'a0000000-0000-4000-8000-000000000001', '[]'::jsonb, null),
    3::bigint,
    'removing a device bumps the epoch');
select is((select count(*) from peeper.devices), 1::bigint, 'the removed device is gone');
select is(
    (select count(*) from peeper.wrapped_keyrings
        where device_id = 'a0000000-0000-4000-8000-000000000001'),
    0::bigint,
    'the removed device''s wrap is gone');

reset role;

-- ---------------------------------------------------------------------------------------------
-- User B sees nothing of A
-- ---------------------------------------------------------------------------------------------

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';

select is((select count(*) from peeper.devices), 0::bigint, 'B sees no device of A');
select is((select count(*) from peeper.wrapped_keyrings), 0::bigint, 'B sees no wrap of A');
select is((select count(*) from peeper.account_epoch), 0::bigint, 'B sees no epoch of A');
select is(peeper.has_account_key(), false, 'B has no key');
select is((select count(*) from peeper.read_recovery()), 0::bigint, 'B reads no recovery of A');
select throws_ok(
    $$ select peeper."commit"(2, null, null, '[]'::jsonb, null) $$,
    'PT409', null, 'B cannot use A''s epoch');

reset role;

-- ---------------------------------------------------------------------------------------------
-- Pairing (as A)
-- ---------------------------------------------------------------------------------------------

set local role authenticated;
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated"}';

select lives_ok(
    $$ select peeper.request_approval('a0000000-0000-4000-8000-000000000003', 'Phone',
                                      ('\x' || repeat('03', 32))::bytea, ('\x' || repeat('33', 32))::bytea) $$,
    'a new device asks for approval');
select is((select count(*) from peeper.approval_requests), 1::bigint, 'the request is pending');

select throws_ok(
    $$ select peeper.reveal_pairing('a0000000-0000-4000-8000-000000000003', ('\x' || repeat('44', 16))::bytea) $$,
    'PT409', null, 'a reveal before the answer is refused');

select lives_ok(
    $$ select peeper.respond_pairing('a0000000-0000-4000-8000-000000000003',
                                     'a0000000-0000-4000-8000-000000000002',
                                     ('\x' || repeat('02', 32))::bytea, ('\x' || repeat('55', 16))::bytea) $$,
    'the approver answers');
select throws_ok(
    $$ select peeper.respond_pairing('a0000000-0000-4000-8000-000000000003',
                                     'a0000000-0000-4000-8000-000000000002',
                                     ('\x' || repeat('02', 32))::bytea, ('\x' || repeat('66', 16))::bytea) $$,
    'PT409', null, 'the answer is set once');

select lives_ok(
    $$ select peeper.reveal_pairing('a0000000-0000-4000-8000-000000000003', ('\x' || repeat('44', 16))::bytea) $$,
    'the new device reveals after the answer');
select throws_ok(
    $$ select peeper.reveal_pairing('a0000000-0000-4000-8000-000000000003', ('\x' || repeat('77', 16))::bytea) $$,
    'PT409', null, 'the reveal is set once');
select is((select revealed_nonce from peeper.approval_requests), ('\x' || repeat('44', 16))::bytea,
    'the first reveal stays');

select is(
    peeper."commit"(
        3,
        jsonb_build_object('device_id', 'a0000000-0000-4000-8000-000000000003', 'name', 'Phone',
                           'public_key', '\x' || repeat('03', 32)),
        null, '[]'::jsonb, null),
    4::bigint,
    'adding the approved device');
select is((select count(*) from peeper.approval_requests), 0::bigint, 'adding clears its request');

select throws_ok(
    $$ select peeper.respond_pairing('a0000000-0000-4000-8000-0000000000ee',
                                     'a0000000-0000-4000-8000-000000000002',
                                     ('\x' || repeat('02', 32))::bytea, ('\x' || repeat('55', 16))::bytea) $$,
    'PT404', null, 'answering an unknown request is not found');
select throws_ok(
    $$ select peeper.deny_pairing('a0000000-0000-4000-8000-0000000000ee') $$,
    'PT404', null, 'denying an unknown request is not found');

select lives_ok(
    $$ select peeper.request_approval('a0000000-0000-4000-8000-000000000004', 'Tablet',
                                      ('\x' || repeat('04', 32))::bytea, ('\x' || repeat('34', 32))::bytea) $$,
    'a second request');
select lives_ok($$ select peeper.deny_pairing('a0000000-0000-4000-8000-000000000004') $$,
    'a live request can be denied');
select is((select count(*) from peeper.approval_requests), 0::bigint, 'the denied request is gone');

select lives_ok(
    $$ select peeper.request_approval('a0000000-0000-4000-8000-000000000005', 'Old',
                                      ('\x' || repeat('05', 32))::bytea, ('\x' || repeat('35', 32))::bytea) $$,
    'a request that will expire');

reset role;
update peeper.approval_requests set expires_at = now() - interval '1 second'
    where device_id = 'a0000000-0000-4000-8000-000000000005';
set local role authenticated;
set local request.jwt.claims to '{"sub":"11111111-1111-4111-8111-111111111111","role":"authenticated"}';

select is((select count(*) from peeper.approval_requests), 0::bigint, 'an expired request is not listed');
select throws_ok(
    $$ select peeper.respond_pairing('a0000000-0000-4000-8000-000000000005',
                                     'a0000000-0000-4000-8000-000000000002',
                                     ('\x' || repeat('02', 32))::bytea, ('\x' || repeat('55', 16))::bytea) $$,
    'PT404', null, 'an expired request cannot be answered');
select throws_ok(
    $$ select peeper.deny_pairing('a0000000-0000-4000-8000-000000000005') $$,
    'PT404', null, 'an expired request cannot be denied');

-- Three requests so far this hour; seven more fit, the eleventh is limited.
do $$
begin
    for i in 6..12 loop
        perform peeper.request_approval(
            ('a0000000-0000-4000-8000-0000000000' || lpad(i::text, 2, '0'))::uuid, 'D',
            ('\x' || repeat('06', 32))::bytea, ('\x' || repeat('36', 32))::bytea);
    end loop;
end;
$$;
select throws_ok(
    $$ select peeper.request_approval('a0000000-0000-4000-8000-000000000013', 'D',
                                      ('\x' || repeat('06', 32))::bytea, ('\x' || repeat('36', 32))::bytea) $$,
    'PT429', null, 'the eleventh pairing request in an hour is limited');

-- Two recovery reads so far this hour; eighteen more fit, the twenty-first is limited.
do $$
begin
    for i in 1..18 loop
        perform * from peeper.read_recovery();
    end loop;
end;
$$;
select throws_ok($$ select * from peeper.read_recovery() $$, 'PT429', null,
    'the twenty-first recovery read in an hour is limited');

-- ---------------------------------------------------------------------------------------------
-- Records (as A). An hlc is `<13-digit unix ms>-<6-digit counter>-<device uuid>`.
-- ---------------------------------------------------------------------------------------------

select is(
    peeper.put_records(jsonb_build_array(jsonb_build_object(
        'record_id', 'b0000000-0000-4000-8000-000000000001', 'kind', 'camera',
        'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000002',
        'deleted', false, 'envelope', '\x' || repeat('ee', 50)))),
    1,
    'a new record is written');
select is(
    peeper.put_records(jsonb_build_array(jsonb_build_object(
        'record_id', 'b0000000-0000-4000-8000-000000000001', 'kind', 'camera',
        'hlc', '1700000000000-000000-a0000000-0000-4000-8000-000000000002',
        'deleted', false, 'envelope', '\x' || repeat('ef', 50)))),
    0,
    'an older record is skipped');
select is(
    peeper.put_records(jsonb_build_array(jsonb_build_object(
        'record_id', 'b0000000-0000-4000-8000-000000000001', 'kind', 'camera',
        'hlc', '1700000000002-000000-a0000000-0000-4000-8000-000000000002', 'deleted', true))),
    1,
    'a newer tombstone replaces it');
select is((select deleted from peeper.records), true, 'the tombstone is stored');
select throws_ok(
    $$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
           'record_id', 'b0000000-0000-4000-8000-000000000002', 'kind', 'camera',
           'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000002',
           'deleted', false))) $$,
    'PT400', null, 'a live record needs an envelope');
select throws_ok($$ insert into peeper.records (user_id, record_id, kind, hlc)
                    values ('11111111-1111-4111-8111-111111111111',
                            'b0000000-0000-4000-8000-000000000003', 'camera', 'x') $$,
    '42501', null, 'records are not written directly');

-- The hlc form is checked.
select throws_ok(
    $$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
           'record_id', 'b0000000-0000-4000-8000-000000000004', 'kind', 'camera',
           'hlc', 'zzzzzzzzzzzzz', 'deleted', true))) $$,
    'PT400', null, 'an hlc of the wrong form is refused');
select throws_ok(
    $$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
           'record_id', 'b0000000-0000-4000-8000-000000000004', 'kind', 'camera',
           'hlc', '1700000000002-000000-A0000000-0000-4000-8000-000000000002', 'deleted', true))) $$,
    'PT400', null, 'an hlc with upper-case hex is refused');

-- At most 24 hours ahead of the server clock; a far-future tombstone cannot be planted.
select throws_ok(
    format($$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
                  'record_id', 'b0000000-0000-4000-8000-000000000001', 'kind', 'camera',
                  'hlc', '%s-000000-a0000000-0000-4000-8000-000000000002', 'deleted', true))) $$,
           lpad(((extract(epoch from now()) * 1000)::bigint + 25 * 3600 * 1000)::text, 13, '0')),
    'PT400', null, 'a tombstone more than 24 hours ahead is refused');
select is((select hlc from peeper.records where record_id = 'b0000000-0000-4000-8000-000000000001'),
    '1700000000002-000000-a0000000-0000-4000-8000-000000000002',
    'the refused tombstone changed nothing');
select is(
    peeper.put_records(jsonb_build_array(jsonb_build_object(
        'record_id', 'b0000000-0000-4000-8000-000000000001', 'kind', 'camera',
        'hlc', lpad(((extract(epoch from now()) * 1000)::bigint + 23 * 3600 * 1000)::text, 13, '0')
               || '-000000-a0000000-0000-4000-8000-000000000002',
        'deleted', false, 'envelope', '\x' || repeat('ee', 50)))),
    1,
    'an hlc 23 hours ahead is still taken');

reset role;

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select is((select count(*) from peeper.records), 0::bigint, 'B sees no record of A');
reset role;

-- ---------------------------------------------------------------------------------------------
-- Quotas and write rate limits (as B). Rows are seeded as the owner.
-- ---------------------------------------------------------------------------------------------

-- Row cap: 10000 rows held, one more is over.
insert into peeper.records (user_id, record_id, kind, hlc, deleted)
select '22222222-2222-4222-8222-222222222222', gen_random_uuid(), 'camera',
       '1700000000000-000000-a0000000-0000-4000-8000-000000000009', true
from generate_series(1, 10000);

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select throws_ok(
    $$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
           'record_id', 'c0000000-0000-4000-8000-000000000001', 'kind', 'camera',
           'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009', 'deleted', true))) $$,
    'PT413', null, 'a write past the row cap is refused');
select is((select count(*) from peeper.records), 10000::bigint, 'the refused write left nothing');
-- Overwriting a held row does not grow the account, so it still works at the cap.
select is(
    peeper.put_records(jsonb_build_array(jsonb_build_object(
        'record_id', (select record_id from peeper.records limit 1), 'kind', 'camera',
        'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009', 'deleted', true))),
    1,
    'an update at the row cap is taken');
reset role;

-- Byte cap: 128 envelopes of 256 KiB are exactly 32 MiB; one more byte is over.
delete from peeper.records where user_id = '22222222-2222-4222-8222-222222222222';
insert into peeper.records (user_id, record_id, kind, hlc, deleted, envelope)
select '22222222-2222-4222-8222-222222222222', gen_random_uuid(), 'camera',
       '1700000000000-000000-a0000000-0000-4000-8000-000000000009', false,
       decode(repeat('ab', 262144), 'hex')
from generate_series(1, 128);

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select throws_ok(
    $$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
           'record_id', 'c0000000-0000-4000-8000-000000000002', 'kind', 'camera',
           'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009',
           'deleted', false, 'envelope', '\x01'))) $$,
    'PT413', null, 'a write past the byte cap is refused');

-- Per-call caps, checked before anything is read or counted.
select throws_ok(
    format($$ select peeper.put_records(%L::jsonb) $$,
        (select jsonb_agg(jsonb_build_object(
             'record_id', gen_random_uuid(), 'kind', 'camera',
             'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009',
             'deleted', false, 'envelope', '\x' || repeat('ab', 262144)))
         from generate_series(1, 5))),
    'PT413', null, 'more than 1 MiB of envelopes in one call is refused');
select throws_ok(
    format($$ select peeper.put_records(%L::jsonb) $$,
        jsonb_build_array(jsonb_build_object(
            'record_id', 'c0000000-0000-4000-8000-000000000003', 'kind', 'camera',
            'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009',
            'deleted', false, 'envelope', '\x' || repeat('ab', 262145)))),
    'PT413', null, 'an envelope over 256 KiB is refused');
reset role;

-- Devices and wraps (as B, who still holds 32 MiB of envelopes): at most 32 devices, and wraps
-- count toward the storage quota. Devices are seeded as the owner.
insert into peeper.devices (user_id, device_id, name, public_key)
select '22222222-2222-4222-8222-222222222222', gen_random_uuid(), 'device ' || g,
       decode(repeat('11', 32), 'hex')
from generate_series(1, 32 - (select count(*) from peeper.devices
                              where user_id = '22222222-2222-4222-8222-222222222222')) g;

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select throws_ok(
    $$ select peeper."commit"(
           (select coalesce(max(epoch), 0) from peeper.account_epoch),
           jsonb_build_object('device_id', 'd0000000-0000-4000-8000-000000000033', 'name', 'one more',
                              'public_key', '\x' || repeat('22', 32))) $$,
    'PT413', null, 'a 33rd device is refused');
select throws_ok(
    $$ select peeper."commit"(
           (select coalesce(max(epoch), 0) from peeper.account_epoch), null, null,
           (select jsonb_agg(jsonb_build_object('device_id', gen_random_uuid(), 'wrapped', '\x01'))
            from generate_series(1, 33))) $$,
    'PT400', null, 'more wraps than devices in one commit is refused');
select throws_ok(
    $$ select peeper."commit"(
           (select coalesce(max(epoch), 0) from peeper.account_epoch), null, null,
           jsonb_build_array(jsonb_build_object(
               'device_id', (select d.device_id from peeper.devices d
                             where not exists (select 1 from peeper.wrapped_keyrings w
                                               where w.device_id = d.device_id)
                             limit 1),
               'wrapped', '\x' || repeat('ab', 64)))) $$,
    'PT413', null, 'a wrap that grows the account past its storage quota is refused');
select throws_ok(
    $$ select peeper."commit"(
           (select coalesce(max(epoch), 0) from peeper.account_epoch), null, null, '[]'::jsonb,
           jsonb_build_object('recipient', '\x' || repeat('01', 32),
                              'wrapped', '\x' || repeat('ab', 64))) $$,
    'PT413', null, 'a recovery wrap alone that grows a full account is refused');
-- B has never had a commit taken, so its epoch is still 0 after all the refusals above.
select is((select coalesce(max(epoch), 0) from peeper.account_epoch), 0::bigint,
    'a refused commit leaves the epoch unchanged');
select lives_ok(
    $$ select peeper."commit"(
           (select coalesce(max(epoch), 0) from peeper.account_epoch), null,
           (select d.device_id from peeper.devices d
            where not exists (select 1 from peeper.wrapped_keyrings w
                              where w.device_id = d.device_id)
            limit 1)) $$,
    'a commit that shrinks a full account is taken');
reset role;

-- Hourly byte budget: 64 MiB of envelopes per account. Tombstones carry no bytes.
insert into peeper_private.rate_events (user_id, kind, amount)
values ('22222222-2222-4222-8222-222222222222', 'record_bytes', 64 * 1024 * 1024);

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select throws_ok(
    $$ select peeper.put_records(jsonb_build_array(jsonb_build_object(
           'record_id', 'c0000000-0000-4000-8000-000000000004', 'kind', 'camera',
           'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009',
           'deleted', false, 'envelope', '\x01'))) $$,
    'PT429', null, 'envelope bytes past the hourly budget are limited');
select is(
    peeper.put_records(jsonb_build_array(jsonb_build_object(
        'record_id', 'c0000000-0000-4000-8000-000000000005', 'kind', 'camera',
        'hlc', '1700000000001-000000-a0000000-0000-4000-8000-000000000009', 'deleted', true))),
    1,
    'a tombstone still goes through when the byte budget is used up');
reset role;

-- Write rates: 600 put_records calls and 60 commits per hour.
insert into peeper_private.rate_events (user_id, kind)
select '22222222-2222-4222-8222-222222222222', k
from (values ('records', 600), ('commit', 60)) as caps (k, n), generate_series(1, caps.n);

set local role authenticated;
set local request.jwt.claims to '{"sub":"22222222-2222-4222-8222-222222222222","role":"authenticated"}';
select throws_ok($$ select peeper.put_records('[]'::jsonb) $$, 'PT429', null,
    'put_records past its hourly limit is limited');
select throws_ok($$ select peeper."commit"(0, null, null, '[]'::jsonb, null) $$, 'PT429', null,
    'commit past its hourly limit is limited');
-- Input is checked before the rate, so a malformed call is refused as such, not as limited.
select throws_ok($$ select peeper.put_records('{}'::jsonb) $$, 'PT400', null,
    'malformed records are refused before the rate limit');
select throws_ok($$ select peeper."commit"(-1) $$, 'PT400', null,
    'a malformed commit is refused before the rate limit');
reset role;

select * from finish();

rollback;
