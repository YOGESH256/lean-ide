"use strict";
// The parts of the API tester plugin that need no editor and no network: reading a request
// file, filling in names, checking an address, and reading the bytes of a reply.
// Run with: node --test parse.test.cjs

const assert = require("node:assert/strict");
const test = require("node:test");
const { parse, parseEnv, fill, ready, readable, sizeOf, why } = require("../../../../kits/api-tester/plugins/api/api.cjs");

test("a file with several requests is read as people write it", () => {
  const text = [
    "@host = https://api.example.com",
    "@users = {{host}}/users",
    "",
    "### List the users",
    "# only the first page",
    "GET {{users}}",
    "  ?page=1",
    "  &size=20",
    "Accept: application/json",
    "",
    "### Make a user",
    "post {{users}} HTTP/1.1",
    "Content-Type: application/json",
    "X-Note: a: b",
    "",
    "{",
    '  "name": "Ravi"',
    "}",
    "",
    "",
    "###",
    "# @name health",
    "example.com/health",
  ].join("\r\n");
  const { requests, variables } = parse(text);
  assert.deepEqual(variables, { host: "https://api.example.com", users: "{{host}}/users" });
  assert.deepEqual(
    requests.map((request) => [request.name, request.line, request.method, request.url]),
    [
      ["List the users", 6, "GET", "{{users}}?page=1&size=20"],
      ["Make a user", 12, "POST", "{{users}}"],
      ["health", 23, "GET", "example.com/health"],
    ],
  );
  assert.deepEqual(requests[0].headers, [["Accept", "application/json"]]);
  assert.equal(requests[0].body, "");
  // A colon inside a value belongs to the value; the body keeps its own lines and indent,
  // without the empty lines after it.
  assert.deepEqual(requests[1].headers, [["Content-Type", "application/json"], ["X-Note", "a: b"]]);
  assert.equal(requests[1].body, '{\n  "name": "Ravi"\n}');
});

test("a file with nothing to send holds no request, and a bad header is named", () => {
  assert.deepEqual(parse("").requests, []);
  assert.deepEqual(parse("# only a note\n\n@host = x\n### a heading and nothing else\n").requests, []);
  const { requests } = parse("GET https://example.com\nthis is not a header\n");
  assert.match(requests[0].problem, /^Line 2 is not a header/);
  assert.match(ready(requests[0], {}).problem, /^Line 2 is not a header/);
});

test("names in double braces are filled in, and a name without a value is said", () => {
  const missing = new Set();
  assert.equal(fill("{{a}}/{{ b }}/{{c}}", { a: "1", b: "{{a}}2" }, missing), "1/12/{{c}}");
  assert.deepEqual([...missing], ["c"]);
  assert.match(fill("{{$timestamp}}", {}, new Set()), /^\d{10}$/);
  assert.match(fill("{{$guid}}", {}, new Set()), /^[0-9a-f-]{36}$/);
  // A value that names itself does not go round for ever.
  assert.equal(typeof fill("{{a}}", { a: "{{a}}" }, new Set()), "string");
  // Names that every object has are not values.
  const none = new Set();
  fill("{{constructor}}", {}, none);
  assert.deepEqual([...none], ["constructor"]);
});

test("a request is made ready: values filled in and the address made whole", () => {
  const { requests, variables } = parse("@host = api.example.com\n@token = abc\nPOST {{host}}/users\nAuthorization: Bearer {{token}}\n\n{\"id\": \"{{token}}\"}\n");
  assert.deepEqual(ready(requests[0], variables), {
    method: "POST",
    url: "https://api.example.com/users",
    headers: [["Authorization", "Bearer abc"]],
    body: '{"id": "abc"}',
  });
  // A server on this computer is spoken to without "https".
  assert.equal(ready(parse("localhost:3000/x").requests[0], {}).url, "http://localhost:3000/x");
  assert.equal(ready(parse("127.0.0.1:8080").requests[0], {}).url, "http://127.0.0.1:8080/");
  assert.match(ready(parse("GET {{nope}}/x\nX: {{other}}").requests[0], {}).problem, /^\{\{nope\}\}, \{\{other\}\} have no value\. Add a line like "@nope = \.\.\."/);
  assert.match(ready(parse("GET ftp://example.com/file").requests[0], {}).problem, /^Only http and https/);
  assert.match(ready(parse("GET https://").requests[0], {}).problem, /^This is not an address: https:\/\/$/);
});

test("a .env file is read for keys that do not belong in a request file", () => {
  assert.deepEqual(parseEnv('# keys\nTOKEN=abc\nexport NAME = "Ravi K"\nEMPTY=\n\nnot a line\nQUOTED=\'x y\'\n'), { TOKEN: "abc", NAME: "Ravi K", EMPTY: "", QUOTED: "x y" });
});

test("the bytes of a reply become lines, and what is not text is not shown as text", () => {
  const json = readable(Buffer.from('{"name":"Ravi","tags":["a","b"]}'), "application/json; charset=utf-8");
  assert.equal(json.ending, "json");
  assert.deepEqual(json.lines, ["{", '  "name": "Ravi",', '  "tags": [', '    "a",', '    "b"', "  ]", "}"]);
  // JSON that says it is plain text is laid out all the same; text that only looks like it is left alone.
  assert.equal(readable(Buffer.from("[1,2]"), "text/plain").ending, "json");
  assert.deepEqual(readable(Buffer.from("{ not json"), "text/plain").lines, ["{ not json"]);
  assert.equal(readable(Buffer.from("<p>hi</p>\n<p>there</p>"), "text/html").lines.length, 2);
  assert.equal(readable(Buffer.from("<p>hi</p>"), "text/html").ending, "html");
  assert.equal(readable(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0xff, 0x00]), "image/png").lines, null);
  assert.equal(readable(Buffer.from([0x63, 0x61, 0x66, 0xe9]), "text/plain; charset=latin1").lines[0], "café");
});

test("sizes and failures are said in plain words", () => {
  assert.deepEqual([sizeOf(0), sizeOf(842), sizeOf(1536), sizeOf(3 * 1024 * 1024)], ["0 B", "842 B", "1.5 KB", "3.0 MB"]);
  assert.equal(why(new Error("x"), "stopped"), "Stopped.");
  assert.equal(why(new Error("x"), "late"), "No reply after 30 seconds.");
  assert.equal(why({ cause: { code: "ENOTFOUND", hostname: "nope.invalid" } }, ""), "There is no server with that name: nope.invalid");
  assert.match(why({ cause: { code: "ECONNREFUSED" } }, ""), /^Nothing answers at that address/);
  assert.equal(why(new TypeError("Request with GET/HEAD method cannot have body."), ""), "Could not send: Request with GET/HEAD method cannot have body.");
});
