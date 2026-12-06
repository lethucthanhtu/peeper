#!/usr/bin/env node
'use strict';

// Peeper for Claude Desktop: a stdio <-> Streamable HTTP proxy (MCPB extension entry point).
//
// Claude Desktop starts this file with its bundled Node and talks MCP over stdin and stdout, one
// JSON-RPC message per line. Every message is POSTed to Peeper's in-app MCP server on loopback
// (http://127.0.0.1:<port>/mcp) with `Authorization: Bearer <token>`; every answer goes back to
// stdout, one message per line.
//
// Rules this file keeps:
//  - Only Node built-ins, no dependencies.
//  - The host is hardcoded to 127.0.0.1; only the port comes from the environment.
//  - The token comes from the environment only and is never logged, echoed or put in an error.
//  - stdout carries the protocol and nothing else; diagnostics go to the `log` callback (stderr).
//  - A broken setting or an unreachable Peeper becomes a JSON-RPC error, never a crash.

const http = require('node:http');
const readline = require('node:readline');
const { StringDecoder } = require('node:string_decoder');

const HOST = '127.0.0.1';
const MCP_PATH = '/mcp';
const MAX_RESPONSE_BYTES = 16 * 1024 * 1024;
const REQUEST_TIMEOUT_MS = 70_000;
const SHUTDOWN_GRACE_MS = 5_000;
const ERROR_CODE = -32000;
const PARSE_ERROR_CODE = -32700;

const MESSAGES = {
  notRunning:
    'Peeper is not running, or AI agent access is off. Start Peeper and turn on Settings > MCP > Allow AI agents.',
  tokenRefused:
    'Peeper refused the token. Copy it again from Peeper Settings > MCP and update the extension settings.',
  forbidden:
    'Peeper refused this request (HTTP 403). Check that the port in the extension settings is the one shown in Peeper Settings > MCP.',
  notFound:
    'Peeper did not recognise this address (HTTP 404). Check that the port in the extension settings matches Peeper Settings > MCP.',
  timeout: 'Peeper did not answer in time. Check that Peeper is responding, then try again.',
  tooLarge: 'Peeper sent an answer that is too large to relay.',
  badAnswer: 'Peeper sent an answer this extension cannot read.',
  noAnswer: 'Peeper ended the connection without answering the request.',
  lost: 'The connection to Peeper was lost before the answer was complete.',
};

const SETTINGS_HINT =
  'Open Claude Desktop > Settings > Extensions > Peeper and enter the port and the token shown in Peeper Settings > MCP.';

class ProxyError extends Error {}

/** Parse a TCP port from the environment (string) or a number; null unless an integer 1..65535. */
function parsePort(value) {
  let n = null;
  if (typeof value === 'number') {
    n = value;
  } else if (typeof value === 'string' && /^\s*\d{1,5}\s*$/.test(value)) {
    n = Number(value);
  }
  return Number.isInteger(n) && n >= 1 && n <= 65535 ? n : null;
}

/** A token must be non-empty printable ASCII so it can sit in an HTTP header. */
function cleanToken(value) {
  const t = typeof value === 'string' ? value.trim() : '';
  return /^[\x21-\x7e]+$/.test(t) ? t : '';
}

/**
 * A streaming Server-Sent Events parser. `write(chunk)` takes a Buffer or string, `end()` flushes.
 * `onData(string)` gets the `data:` lines of each event joined with "\n". Comments and the other
 * fields (event, id, retry) are ignored. An event the stream ends in the middle of is still
 * delivered, which is more forgiving than the SSE standard and what a relay wants.
 */
function createSseParser(onData) {
  const decoder = new StringDecoder('utf8');
  let buf = '';
  let data = [];

  function dispatch() {
    if (data.length === 0) return;
    const joined = data.join('\n');
    data = [];
    onData(joined);
  }

  function line(text) {
    if (text === '') return dispatch();
    if (text[0] === ':') return undefined;
    const colon = text.indexOf(':');
    const field = colon < 0 ? text : text.slice(0, colon);
    let value = colon < 0 ? '' : text.slice(colon + 1);
    if (value[0] === ' ') value = value.slice(1);
    if (field === 'data') data.push(value);
    return undefined;
  }

  function feed(text) {
    buf += text;
    let start = 0;
    for (let i = 0; i < buf.length; i++) {
      const c = buf[i];
      if (c !== '\n' && c !== '\r') continue;
      // A "\r" at the very end may be the first half of "\r\n": wait for the next chunk.
      if (c === '\r' && i === buf.length - 1) break;
      line(buf.slice(start, i));
      if (c === '\r' && buf[i + 1] === '\n') i++;
      start = i + 1;
    }
    buf = buf.slice(start);
  }

  return {
    write(chunk) {
      feed(typeof chunk === 'string' ? chunk : decoder.write(chunk));
    },
    end() {
      feed(decoder.end());
      feed('\n');
      dispatch();
    },
  };
}

/** Parse a whole SSE document into the array of its event data strings. */
function parseSse(text) {
  const out = [];
  const parser = createSseParser((d) => out.push(d));
  parser.write(text);
  parser.end();
  return out;
}

/** The ids of the JSON-RPC requests in a message or batch (a request has a method and an id). */
function requestIds(message) {
  const list = Array.isArray(message) ? message : [message];
  const ids = [];
  for (const m of list) {
    if (m && typeof m === 'object' && typeof m.method === 'string' && 'id' in m) ids.push(m.id);
  }
  return ids;
}

function statusMessage(status) {
  if (status === 401) return MESSAGES.tokenRefused;
  if (status === 403) return MESSAGES.forbidden;
  if (status === 404) return MESSAGES.notFound;
  return `Peeper answered with HTTP ${status}. Check that Peeper is up to date and that AI agent access is on in Settings > MCP.`;
}

/** Turn any failure into a short text that never includes request data or the token. */
function failureMessage(err) {
  if (err instanceof ProxyError) return err.message;
  const code = err && typeof err.code === 'string' ? err.code : '';
  if (code === 'PEEPER_TIMEOUT') return MESSAGES.timeout;
  if (['ECONNREFUSED', 'ECONNRESET', 'EPIPE', 'ECONNABORTED', 'EHOSTUNREACH'].includes(code)) {
    return MESSAGES.notRunning;
  }
  return `Could not reach Peeper (${/^[A-Z0-9_]{1,40}$/.test(code) ? code : 'network error'}).`;
}

/**
 * Create the proxy. Options:
 *   port, token   from PEEPER_MCP_PORT / PEEPER_MCP_TOKEN (strings or a number)
 *   input         Readable, newline-delimited JSON-RPC from the client
 *   output        Writable, one JSON-RPC message per line to the client
 *   log           (line: string) => void, diagnostics (never gets the token)
 *   timeoutMs, graceMs, maxResponseBytes   limits, mainly for tests
 * Returns { done }, a promise that settles after input ends and the in-flight requests finish
 * (or after graceMs, when the rest are cut off).
 */
function createProxy(options) {
  const { input, output } = options;
  const log = options.log || (() => {});
  const timeoutMs = options.timeoutMs ?? REQUEST_TIMEOUT_MS;
  const graceMs = options.graceMs ?? SHUTDOWN_GRACE_MS;
  const maxBytes = options.maxResponseBytes ?? MAX_RESPONSE_BYTES;

  const port = parsePort(options.port);
  const token = cleanToken(options.token);
  const problems = [];
  if (port === null) problems.push('the port is missing or is not a number from 1 to 65535');
  if (token === '') problems.push('the token is missing or contains characters that are not allowed');
  const configError = problems.length
    ? `The Peeper extension settings are incomplete: ${problems.join(' and ')}. ${SETTINGS_HINT}`
    : '';
  if (configError) log(configError);

  const state = { sessionId: null, protocolVersion: null };
  const pending = new Set();
  const active = new Set();

  function send(message) {
    output.write(`${JSON.stringify(message)}\n`);
  }

  function replyError(ids, text) {
    log(text);
    for (const id of ids) send({ jsonrpc: '2.0', id, error: { code: ERROR_CODE, message: text } });
  }

  function forward(body, ids, isInitialize) {
    return new Promise((resolve) => {
      const unanswered = new Set(ids);
      let finished = false;
      let req = null;
      let timer = null;

      function finish(err) {
        if (finished) return;
        finished = true;
        clearTimeout(timer);
        if (req) active.delete(req);
        if (err) replyError(unanswered, failureMessage(err));
        else if (unanswered.size > 0) replyError(unanswered, MESSAGES.noAnswer);
        resolve();
      }

      function relay(message) {
        const list = Array.isArray(message) ? message : [message];
        for (const m of list) {
          if (m === null || typeof m !== 'object') continue;
          if (!('method' in m) && 'id' in m) unanswered.delete(m.id);
          if (isInitialize && m.result && typeof m.result.protocolVersion === 'string') {
            state.protocolVersion = m.result.protocolVersion;
          }
          send(m);
        }
      }

      function relayText(text) {
        if (text.trim() === '') return;
        try {
          relay(JSON.parse(text));
        } catch {
          log('Peeper sent a message that is not valid JSON; it was skipped.');
        }
      }

      const headers = {
        'Content-Type': 'application/json',
        Accept: 'application/json, text/event-stream',
        Authorization: `Bearer ${token}`,
        'Content-Length': Buffer.byteLength(body),
      };
      if (isInitialize) {
        state.sessionId = null;
        state.protocolVersion = null;
      } else {
        if (state.sessionId) headers['Mcp-Session-Id'] = state.sessionId;
        if (state.protocolVersion) headers['MCP-Protocol-Version'] = state.protocolVersion;
      }

      function onResponse(res) {
        const status = res.statusCode || 0;
        res.on('error', finish);
        if (status < 200 || status >= 300) {
          res.resume();
          res.on('end', () => finish(new ProxyError(statusMessage(status))));
          return;
        }
        const sid = res.headers['mcp-session-id'];
        if (typeof sid === 'string' && sid !== '') state.sessionId = sid;

        const type = String(res.headers['content-type'] || '').toLowerCase();
        const sse = type.startsWith('text/event-stream') ? createSseParser(relayText) : null;
        const isJson = type.startsWith('application/json');
        const chunks = [];
        let received = 0;

        res.on('data', (chunk) => {
          received += chunk.length;
          if (received > maxBytes) {
            res.destroy();
            finish(new ProxyError(MESSAGES.tooLarge));
            return;
          }
          if (sse) sse.write(chunk);
          else if (isJson) chunks.push(chunk);
        });
        res.on('end', () => {
          if (finished) return;
          if (sse) {
            sse.end();
          } else if (isJson) {
            relayText(Buffer.concat(chunks).toString('utf8'));
          } else if (received > 0) {
            finish(new ProxyError(MESSAGES.badAnswer));
            return;
          }
          finish();
        });
        res.on('close', () => {
          if (!res.complete) finish(new ProxyError(MESSAGES.lost));
        });
      }

      try {
        req = http.request(
          { host: HOST, port, path: MCP_PATH, method: 'POST', headers, agent: false },
          onResponse,
        );
      } catch (err) {
        finish(err);
        return;
      }
      active.add(req);
      req.on('error', finish);
      timer = setTimeout(() => {
        const err = new Error('timeout');
        err.code = 'PEEPER_TIMEOUT';
        req.destroy();
        finish(err);
      }, timeoutMs);
      req.end(body);
    });
  }

  function handleLine(raw) {
    const text = raw.trim();
    if (text === '') return;
    let message;
    try {
      message = JSON.parse(text);
    } catch {
      log('Ignored an input line that is not valid JSON.');
      send({ jsonrpc: '2.0', id: null, error: { code: PARSE_ERROR_CODE, message: 'Parse error' } });
      return;
    }
    const ids = requestIds(message);
    if (configError) {
      if (ids.length > 0) replyError(ids, configError);
      return;
    }
    const isInitialize = !Array.isArray(message) && message && message.method === 'initialize';
    const task = forward(text, ids, isInitialize).finally(() => pending.delete(task));
    pending.add(task);
  }

  const rl = readline.createInterface({ input, crlfDelay: Infinity });
  rl.on('line', handleLine);

  const done = new Promise((resolve) => {
    rl.on('close', () => {
      const grace = setTimeout(() => {
        for (const req of active) req.destroy();
        resolve();
      }, graceMs);
      Promise.allSettled([...pending]).then(() => {
        clearTimeout(grace);
        resolve();
      });
    });
  });

  return { done };
}

function main(env = process.env) {
  const log = (line) => process.stderr.write(`[peeper] ${line}\n`);
  process.stdout.on('error', () => process.exit(0));
  const proxy = createProxy({
    port: env.PEEPER_MCP_PORT,
    token: env.PEEPER_MCP_TOKEN,
    input: process.stdin,
    output: process.stdout,
    log,
  });
  proxy.done.then(() => process.stdout.write('', () => process.exit(0)));
}

module.exports = {
  createProxy,
  createSseParser,
  parseSse,
  parsePort,
  requestIds,
  MESSAGES,
  HOST,
  MAX_RESPONSE_BYTES,
  REQUEST_TIMEOUT_MS,
};

if (require.main === module) main();
