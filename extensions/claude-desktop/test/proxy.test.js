'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const http = require('node:http');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { PassThrough, Writable } = require('node:stream');

const { createProxy, parseSse, MESSAGES } = require('../server/proxy.js');

// Shaped like a real Peeper token, but random-looking and not a real one.
const TOKEN = 'pmcp_Zk3Qw9Lm2Xa7Rt5Vb8Nc1Hd4Jf6Gs0YpUeWiOoAqTxM';

const INIT = { jsonrpc: '2.0', id: 1, method: 'initialize', params: {} };
const LIST = { jsonrpc: '2.0', id: 2, method: 'tools/list' };
const NOTIFY = { jsonrpc: '2.0', method: 'notifications/initialized' };

/** A fake Peeper on 127.0.0.1, port 0. `handler(req, res, body)` answers; requests are recorded. */
async function fakeServer(handler) {
  const requests = [];
  const sockets = new Set();
  const server = http.createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const body = Buffer.concat(chunks).toString('utf8');
      requests.push({ method: req.method, url: req.url, headers: req.headers, body });
      handler(req, res, body, requests.length);
    });
  });
  server.on('connection', (s) => {
    sockets.add(s);
    s.on('close', () => sockets.delete(s));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  return {
    port: server.address().port,
    requests,
    async close() {
      for (const s of sockets) s.destroy();
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

function json(res, value, headers = {}) {
  res.writeHead(200, { 'Content-Type': 'application/json', ...headers });
  res.end(JSON.stringify(value));
}

/** A port nothing listens on: bind, note the port, close. */
async function closedPort() {
  const server = http.createServer();
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  await new Promise((resolve) => server.close(resolve));
  return port;
}

/** Drive a proxy in-process. `send` writes one line; `finish` ends input and waits for `done`. */
function startProxy(options) {
  const input = new PassThrough();
  const stdout = [];
  const logs = [];
  const waiters = [];
  const output = new Writable({
    write(chunk, _enc, cb) {
      stdout.push(chunk.toString('utf8'));
      cb();
      for (const w of waiters.splice(0)) w();
    },
  });
  const proxy = createProxy({
    token: TOKEN,
    ...options,
    input,
    output,
    log: (line) => logs.push(line),
  });
  const lines = () => stdout.join('').split('\n').filter((l) => l !== '');
  return {
    logs,
    lines,
    messages: () => lines().map((l) => JSON.parse(l)),
    stdoutText: () => stdout.join(''),
    send(message) {
      input.write(typeof message === 'string' ? `${message}\n` : `${JSON.stringify(message)}\n`);
    },
    async waitForLines(n) {
      while (lines().length < n) {
        await new Promise((resolve) => {
          waiters.push(resolve);
          setTimeout(resolve, 2000);
        });
        assert.ok(lines().length >= n, `expected ${n} output lines, got ${lines().length}`);
      }
    },
    async finish() {
      input.end();
      await proxy.done;
    },
  };
}

/** Run lines through a proxy to completion. */
async function run(options, messages) {
  const p = startProxy(options);
  for (const m of messages) p.send(m);
  await p.finish();
  return p;
}

function assertNoToken(p) {
  assert.ok(!p.stdoutText().includes(TOKEN), 'token leaked to stdout');
  assert.ok(!p.logs.join('\n').includes(TOKEN), 'token leaked to the log');
  assert.ok(!p.stdoutText().includes('Bearer'), 'Authorization value leaked to stdout');
}

test('relays an application/json answer as one line', async () => {
  const answer = { jsonrpc: '2.0', id: 2, result: { tools: [{ name: 'list_cameras' }] } };
  const srv = await fakeServer((_q, res) => json(res, answer));
  try {
    const p = await run({ port: srv.port }, [LIST]);
    assert.deepEqual(p.messages(), [answer]);
    assert.equal(p.lines().length, 1);
    assert.equal(srv.requests.length, 1);
    assert.equal(srv.requests[0].method, 'POST');
    assert.equal(srv.requests[0].url, '/mcp');
    assert.deepEqual(JSON.parse(srv.requests[0].body), LIST);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('relays a JSON array answer as one line per message', async () => {
  const a = { jsonrpc: '2.0', id: 1, result: {} };
  const b = { jsonrpc: '2.0', id: 2, result: {} };
  const srv = await fakeServer((_q, res) => json(res, [a, b]));
  try {
    const p = await run({ port: srv.port }, [[INIT, LIST]]);
    assert.deepEqual(p.messages(), [a, b]);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('relays text/event-stream answers: several events, multi-line data, split chunks', async () => {
  const srv = await fakeServer((_q, res) => {
    res.writeHead(200, { 'Content-Type': 'text/event-stream' });
    // The first event carries one JSON message over two data lines; chunks cut lines in half.
    res.write(': keep-alive\r\nid: 1\r\nevent: message\r\ndata: {"jsonrpc":"2.0",\r\ndata: "method":"notifications/progress"}\r');
    res.write('\n\r\n');
    res.write('data: {"jsonrpc":"2.0","id":2,');
    setTimeout(() => {
      res.write('"result":{"ok":true}}\n\n');
      res.end();
    }, 20);
  });
  try {
    const p = await run({ port: srv.port }, [LIST]);
    assert.deepEqual(p.messages(), [
      { jsonrpc: '2.0', method: 'notifications/progress' },
      { jsonrpc: '2.0', id: 2, result: { ok: true } },
    ]);
    assert.equal(p.lines().length, 2);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('parseSse joins data lines with a newline and ignores comments and other fields', () => {
  assert.deepEqual(parseSse('data: a\ndata: b\n\n: note\nevent: x\ndata:c\n\n'), ['a\nb', 'c']);
  assert.deepEqual(parseSse('data: one\r\n\r\ndata: two\r\n\r\n'), ['one', 'two']);
  assert.deepEqual(parseSse('data: last without blank line'), ['last without blank line']);
  assert.deepEqual(parseSse('event: ping\n\n'), []);
  assert.deepEqual(parseSse('data:\ndata: x\n\n'), ['\nx']);
});

test('a 202 answer to a notification writes nothing', async () => {
  const srv = await fakeServer((_q, res) => {
    res.writeHead(202);
    res.end();
  });
  try {
    const p = await run({ port: srv.port }, [NOTIFY]);
    assert.equal(p.stdoutText(), '');
    assert.equal(srv.requests.length, 1);
    assert.deepEqual(p.logs, []);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('sends Authorization, Content-Type, Accept and a loopback Host, and never an Origin', async () => {
  const srv = await fakeServer((_q, res) => json(res, { jsonrpc: '2.0', id: 2, result: {} }));
  try {
    const p = await run({ port: srv.port }, [LIST]);
    const h = srv.requests[0].headers;
    assert.equal(h.authorization, `Bearer ${TOKEN}`);
    assert.equal(h['content-type'], 'application/json');
    assert.equal(h.accept, 'application/json, text/event-stream');
    assert.equal(h.host, `127.0.0.1:${srv.port}`);
    assert.equal(h.origin, undefined);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('echoes Mcp-Session-Id and MCP-Protocol-Version on later requests', async () => {
  const srv = await fakeServer((_q, res, body) => {
    const m = JSON.parse(body);
    if (m.method === 'initialize') {
      json(res, { jsonrpc: '2.0', id: m.id, result: { protocolVersion: '2025-06-18' } }, { 'Mcp-Session-Id': 'sess-123' });
    } else if (m.id !== undefined) {
      json(res, { jsonrpc: '2.0', id: m.id, result: {} });
    } else {
      res.writeHead(202);
      res.end();
    }
  });
  try {
    const p = startProxy({ port: srv.port });
    p.send(INIT);
    await p.waitForLines(1);
    p.send(NOTIFY);
    p.send(LIST);
    await p.waitForLines(2);
    await p.finish();
    const [first, ...later] = srv.requests;
    assert.equal(first.headers['mcp-session-id'], undefined);
    assert.equal(first.headers['mcp-protocol-version'], undefined);
    assert.equal(later.length, 2);
    for (const r of later) {
      assert.equal(r.headers['mcp-session-id'], 'sess-123');
      assert.equal(r.headers['mcp-protocol-version'], '2025-06-18');
    }
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('a new initialize starts without the old session', async () => {
  const srv = await fakeServer((_q, res, body) => {
    const m = JSON.parse(body);
    json(res, { jsonrpc: '2.0', id: m.id, result: { protocolVersion: '2025-06-18' } }, { 'Mcp-Session-Id': `s${m.id}` });
  });
  try {
    const p = startProxy({ port: srv.port });
    p.send(INIT);
    await p.waitForLines(1);
    p.send({ ...INIT, id: 7 });
    await p.waitForLines(2);
    await p.finish();
    assert.equal(srv.requests[1].headers['mcp-session-id'], undefined);
  } finally {
    await srv.close();
  }
});

test('401 becomes a JSON-RPC error with the token-refused text, and the token stays secret', async () => {
  // Even a server that echoes the token in its error body must not get it relayed.
  const srv = await fakeServer((_q, res) => {
    res.writeHead(401, { 'Content-Type': 'text/plain' });
    res.end(`bad token ${TOKEN}`);
  });
  try {
    const p = await run({ port: srv.port }, [LIST]);
    assert.deepEqual(p.messages(), [
      { jsonrpc: '2.0', id: 2, error: { code: -32000, message: MESSAGES.tokenRefused } },
    ]);
    assert.match(MESSAGES.tokenRefused, /refused the token/);
    assert.deepEqual(p.logs, [MESSAGES.tokenRefused]);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('403, 404 and other statuses each get their own message', async () => {
  for (const [status, expected] of [
    [403, MESSAGES.forbidden],
    [404, MESSAGES.notFound],
    [500, /HTTP 500/],
    [503, /HTTP 503/],
  ]) {
    const srv = await fakeServer((_q, res) => {
      res.writeHead(status);
      res.end();
    });
    try {
      const p = await run({ port: srv.port }, [LIST]);
      const [m] = p.messages();
      assert.equal(m.id, 2);
      if (typeof expected === 'string') assert.equal(m.error.message, expected);
      else assert.match(m.error.message, expected);
      assertNoToken(p);
    } finally {
      await srv.close();
    }
  }
});

test('an error for a notification is logged but writes nothing to stdout', async () => {
  const srv = await fakeServer((_q, res) => {
    res.writeHead(401);
    res.end();
  });
  try {
    const p = await run({ port: srv.port }, [NOTIFY]);
    assert.equal(p.stdoutText(), '');
    assert.deepEqual(p.logs, [MESSAGES.tokenRefused]);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('connection refused gives the not-running text', async () => {
  const port = await closedPort();
  const p = await run({ port }, [LIST, NOTIFY]);
  assert.deepEqual(p.messages(), [
    { jsonrpc: '2.0', id: 2, error: { code: -32000, message: MESSAGES.notRunning } },
  ]);
  assert.match(MESSAGES.notRunning, /Peeper is not running, or AI agent access is off/);
  assert.equal(p.logs.length, 2);
  assertNoToken(p);
});

test('a connection that is cut mid-answer gives an error, not a hang', async () => {
  const srv = await fakeServer((_q, res) => {
    res.writeHead(200, { 'Content-Type': 'application/json', 'Content-Length': '1000' });
    res.write('{"jsonrpc"');
    setTimeout(() => res.socket.destroy(), 20);
  });
  try {
    const p = await run({ port: srv.port }, [LIST]);
    const [m] = p.messages();
    assert.equal(m.id, 2);
    assert.ok(m.error.message.length > 0);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('a request that gets no answer in time becomes a timeout error', async () => {
  const srv = await fakeServer(() => {});
  try {
    const p = await run({ port: srv.port, timeoutMs: 80 }, [LIST]);
    assert.deepEqual(p.messages(), [
      { jsonrpc: '2.0', id: 2, error: { code: -32000, message: MESSAGES.timeout } },
    ]);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('a 200 with no answer to a request becomes an error', async () => {
  const srv = await fakeServer((_q, res) => json(res, { jsonrpc: '2.0', id: 99, result: {} }));
  try {
    const p = await run({ port: srv.port }, [LIST]);
    // The stray message is relayed; the request that got no answer gets an error.
    const messages = p.messages();
    assert.equal(messages.length, 2);
    assert.equal(messages[1].id, 2);
    assert.equal(messages[1].error.message, MESSAGES.noAnswer);
  } finally {
    await srv.close();
  }
});

test('an answer over the size cap is refused', async () => {
  const srv = await fakeServer((_q, res) => json(res, { jsonrpc: '2.0', id: 2, result: 'x'.repeat(5000) }));
  try {
    const p = await run({ port: srv.port, maxResponseBytes: 1000 }, [LIST]);
    assert.deepEqual(p.messages(), [
      { jsonrpc: '2.0', id: 2, error: { code: -32000, message: MESSAGES.tooLarge } },
    ]);
  } finally {
    await srv.close();
  }
});

test('concurrent requests each get their own answer, one whole line each', async () => {
  const srv = await fakeServer((_q, res, body) => {
    const m = JSON.parse(body);
    // Earlier ids answer later, so the answers cross.
    setTimeout(() => json(res, { jsonrpc: '2.0', id: m.id, result: { n: m.id } }), (10 - m.id) * 15);
  });
  try {
    const p = startProxy({ port: srv.port });
    for (let id = 1; id <= 8; id++) p.send({ jsonrpc: '2.0', id, method: 'tools/list' });
    await p.finish();
    const messages = p.messages();
    assert.equal(messages.length, 8);
    for (const m of messages) assert.deepEqual(m.result, { n: m.id });
    assert.deepEqual(messages.map((m) => m.id).sort((a, b) => a - b), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert.notDeepEqual(messages.map((m) => m.id), [1, 2, 3, 4, 5, 6, 7, 8]);
  } finally {
    await srv.close();
  }
});

test('input ending waits for the request in flight', async () => {
  const srv = await fakeServer((_q, res) => {
    setTimeout(() => json(res, { jsonrpc: '2.0', id: 2, result: { late: true } }), 120);
  });
  try {
    const p = await run({ port: srv.port }, [LIST]);
    assert.deepEqual(p.messages(), [{ jsonrpc: '2.0', id: 2, result: { late: true } }]);
  } finally {
    await srv.close();
  }
});

test('input ending cuts off a request that outlives the grace period', async () => {
  const srv = await fakeServer(() => {});
  try {
    const started = Date.now();
    const p = await run({ port: srv.port, graceMs: 50 }, [LIST]);
    assert.ok(Date.now() - started < 5000);
    assertNoToken(p);
  } finally {
    await srv.close();
  }
});

test('a line that is not JSON gets a parse error and no request', async () => {
  const srv = await fakeServer((_q, res) => json(res, {}));
  try {
    const p = await run({ port: srv.port }, ['{not json', '', '   ']);
    assert.deepEqual(p.messages(), [
      { jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } },
    ]);
    assert.equal(srv.requests.length, 0);
  } finally {
    await srv.close();
  }
});

test('missing or invalid settings answer every request with an error and make no connection', async () => {
  const srv = await fakeServer((_q, res) => json(res, {}));
  try {
    const cases = [
      { port: undefined, token: TOKEN },
      { port: srv.port, token: undefined },
      { port: srv.port, token: '' },
      { port: srv.port, token: 'has space' },
      { port: '', token: TOKEN },
      { port: 'abc', token: TOKEN },
      { port: '0', token: TOKEN },
      { port: '65536', token: TOKEN },
      { port: '80.5', token: TOKEN },
      { port: '-1', token: TOKEN },
    ];
    for (const c of cases) {
      const p = await run(c, [INIT, NOTIFY, LIST]);
      const messages = p.messages();
      assert.deepEqual(messages.map((m) => m.id), [1, 2], JSON.stringify({ ...c, token: '<set>' }));
      for (const m of messages) {
        assert.match(m.error.message, /settings are incomplete/);
        assert.match(m.error.message, /Settings > Extensions > Peeper/);
      }
      assert.match(p.logs[0], /settings are incomplete/);
      assertNoToken(p);
    }
    assert.equal(srv.requests.length, 0);
  } finally {
    await srv.close();
  }
});

test('the port may be given as a string, as the environment does', async () => {
  const srv = await fakeServer((_q, res) => json(res, { jsonrpc: '2.0', id: 2, result: {} }));
  try {
    const p = await run({ port: ` ${srv.port} ` }, [LIST]);
    assert.equal(p.messages()[0].id, 2);
    assert.equal(p.messages()[0].error, undefined);
  } finally {
    await srv.close();
  }
});

test('run as a program: reads PEEPER_MCP_* from the environment and exits 0 when stdin ends', async () => {
  const srv = await fakeServer((_q, res, body) => json(res, { jsonrpc: '2.0', id: JSON.parse(body).id, result: { ok: 1 } }));
  try {
    const script = path.join(__dirname, '..', 'server', 'proxy.js');
    const child = spawn(process.execPath, [script], {
      env: { ...process.env, PEEPER_MCP_PORT: String(srv.port), PEEPER_MCP_TOKEN: TOKEN },
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    assert.ok(!child.spawnargs.join(' ').includes(TOKEN), 'token on the command line');
    let out = '';
    let err = '';
    child.stdout.on('data', (c) => (out += c));
    child.stderr.on('data', (c) => (err += c));
    child.stdin.end(`${JSON.stringify(LIST)}\n`);
    const code = await new Promise((resolve) => child.on('close', resolve));
    assert.equal(code, 0);
    assert.deepEqual(JSON.parse(out), { jsonrpc: '2.0', id: 2, result: { ok: 1 } });
    assert.ok(!out.includes(TOKEN) && !err.includes(TOKEN));
    assert.equal(srv.requests[0].headers.authorization, `Bearer ${TOKEN}`);
  } finally {
    await srv.close();
  }
});

test('run as a program with no settings: stderr explains, requests get errors, exit 0', async () => {
  const script = path.join(__dirname, '..', 'server', 'proxy.js');
  const env = { ...process.env };
  delete env.PEEPER_MCP_PORT;
  delete env.PEEPER_MCP_TOKEN;
  const child = spawn(process.execPath, [script], { env, stdio: ['pipe', 'pipe', 'pipe'] });
  let out = '';
  let err = '';
  child.stdout.on('data', (c) => (out += c));
  child.stderr.on('data', (c) => (err += c));
  child.stdin.end(`${JSON.stringify(INIT)}\n`);
  const code = await new Promise((resolve) => child.on('close', resolve));
  assert.equal(code, 0);
  assert.match(err, /settings are incomplete/);
  assert.match(JSON.parse(out).error.message, /settings are incomplete/);
});
