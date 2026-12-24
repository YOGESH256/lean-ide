"use strict";
// The parts of the API tester plugin that need no editor and no network: reading a request
// file, filling in names, checking an address, and reading the bytes of a reply.
// Run with: node --test parse.test.cjs

const assert = require("node:assert/strict");
const test = require("node:test");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { parse, parseEnv, fill, ready, follow, markOf, findFiles, layOut, readable, cut, wellFormed, sizeOf, why } = require("../../../../kits/api-tester/plugins/api/api.cjs");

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

test("a body is sent as it is written, and a request that only asks sends none", () => {
  const { requests } = parse('GET https://a.example/users\n\n# next: make a user\n### Make a user\nPOST https://a.example/users\n\n{ "a": 1 }\n\n\n');
  // A note under a request that only asks does not become its body.
  assert.equal(requests[0].body, "");
  // The empty lines after a body are not part of it.
  assert.equal(requests[1].body, '{ "a": 1 }');
  // A text that is sent may begin or end with a line that looks like a note: all of it goes.
  assert.equal(parse("POST x.example/notes\nContent-Type: text/markdown\n\n# Shopping list\n").requests[0].body, "# Shopping list");
  assert.equal(parse("POST x.example\n\nline one\n# in the middle\nline two\n// done\n#EOF\n\n").requests[0].body, "line one\n# in the middle\nline two\n// done\n#EOF");
  // A request that only asks, written with a real body all the same, keeps it: that is said
  // when it is sent, not swallowed.
  assert.equal(parse("GET x.example\n\n{ \"a\": 1 }\n").requests[0].body, '{ "a": 1 }');
  assert.equal(parse("HEAD x.example\n\n// only a note\n\n# and another\n").requests[0].body, "");
});

test("an address is taken whole, also with a space in it", () => {
  const spaced = parse("GET https://api.example.com/search?q=hello world").requests[0];
  assert.equal(spaced.url, "https://api.example.com/search?q=hello world");
  assert.equal(ready(spaced, {}).url, "https://api.example.com/search?q=hello%20world");
  assert.equal(parse("GET https://api.example.com/a b HTTP/1.1").requests[0].url, "https://api.example.com/a b");
  assert.deepEqual([parse("delete example.com/x HTTP/2").requests[0].method, parse("delete example.com/x HTTP/2").requests[0].url], ["DELETE", "example.com/x"]);
});

test("the picked request is followed when its file changes, and never swapped for another", () => {
  const list = (text) => parse(text).requests;
  const before = list("### List\nGET a.example/users\n### Delete\nDELETE a.example/users/1\n");
  const picked = { number: 0, mark: markOf(before[0]), count: 2 };
  assert.equal(follow(picked, before), 0);
  // A request pasted above it: it is found one further down. The new one is not taken for it.
  assert.equal(follow(picked, list("### Wipe\nDELETE a.example/users/all\n### List\nGET a.example/users\n### Delete\nDELETE a.example/users/1\n")), 1);
  // Changed where it stands, with as many requests as before: it is still the one.
  assert.equal(follow(picked, list("### List\nGET a.example/users?page=2\n### Delete\nDELETE a.example/users/1\n")), 0);
  // Gone, and another request stands in its place: that cannot be told, so nothing is picked.
  assert.equal(follow(picked, list("### Wipe\nDELETE a.example/users/all\n")), -1);
  assert.equal(follow(picked, []), -1);
});

test("JSON is laid out without changing a single value", () => {
  const sent = '{"id": 12345678901234567890, "price": 1.0, "2": "b", "1": "a", "1": "again", "empty": {}, "none": [ ], "text": "a {b}, [c]: \\"d\\" \\\\", "list": [1, {"x": null}]}';
  assert.deepEqual(layOut(sent).split("\n"), [
    "{",
    '  "id": 12345678901234567890,',
    '  "price": 1.0,',
    '  "2": "b",',
    '  "1": "a",',
    '  "1": "again",',
    '  "empty": {},',
    '  "none": [],',
    '  "text": "a {b}, [c]: \\"d\\" \\\\",',
    '  "list": [',
    "    1,",
    "    {",
    '      "x": null',
    "    }",
    "  ]",
    "}",
  ]);
  assert.deepEqual(readable(Buffer.from('{"id":12345678901234567890,"price":1.0}'), "application/json").lines, ["{", '  "id": 12345678901234567890,', '  "price": 1.0', "}"]);
  assert.deepEqual([layOut("[]"), layOut("{}"), layOut("7"), layOut('"x"')], ["[]", "{}", "7", '"x"']);
});

test("text is cut between characters, and a reply cut short is still text", () => {
  assert.deepEqual([cut("ab😀cd", 3), cut("ab😀cd", 4), cut("abc", 10)], ["ab", "ab😀", "abc"]);
  assert.equal(wellFormed("a\ud83d"), "a\ufffd");
  assert.equal(wellFormed("a😀b"), "a😀b");
  // Only the first bytes of a reply were read, and they end in the middle of a letter.
  const bytes = Buffer.from("café");
  assert.deepEqual(readable(bytes.subarray(0, bytes.length - 1), "text/plain", true).lines, ["caf"]);
  // A whole reply that ends like that is not text.
  assert.equal(readable(bytes.subarray(0, bytes.length - 1), "text/plain").lines, null);
  // A name for the letters that nobody knows: read as the usual ones.
  assert.deepEqual(readable(Buffer.from("héllo"), "text/plain; charset=no-such-letters").lines, ["héllo"]);
});

test("request files near the top are found first, and a search cut short says so", () => {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "lean-api-find-")));
  const put = (name) => {
    fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true });
    fs.writeFileSync(path.join(root, name), "GET example.com\n");
  };
  for (const name of ["users.http", "a/b/c/deep.rest", "assets/readme.txt", "node_modules/pkg/x.http", ".hidden/x.http", "a/b/c/d/e/f/too-deep.http"]) put(name);
  assert.deepEqual(findFiles(root), { found: [path.join(root, "users.http"), path.join(root, "a/b/c/deep.rest")], cutShort: false });
  // A file that must be in the list is, wherever it is; one that does not exist is not.
  assert.deepEqual(findFiles(root, [path.join(root, ".hidden/x.http"), null, path.join(root, "gone.http")]).found.slice(2), [path.join(root, ".hidden/x.http")]);
  // Very many folders: not all are looked into, the file at the top is found all the same,
  // and the search says that it stopped.
  for (let number = 0; number < 2100; number++) fs.mkdirSync(path.join(root, "assets", `folder-${number}`));
  const cutShort = findFiles(root);
  assert.equal(cutShort.found[0], path.join(root, "users.http"));
  assert.equal(cutShort.cutShort, true);
  assert.deepEqual(findFiles(null), { found: [], cutShort: false });
  fs.rmSync(root, { recursive: true, force: true });
});
