const assert = require("node:assert/strict")
const fs = require("node:fs")
const vm = require("node:vm")
const protocol = {}
vm.runInNewContext(fs.readFileSync(require.resolve("../plugins/macos-theme.dock/DockProtocol.js"), "utf8"), protocol)
const parse = value => protocol.parse(JSON.stringify(value))
const name = '<b>$(echo "hi")\nhello.pdf'
const file = { name, kind: "file", size: 12, modified: 1, mime: "application/pdf" }
const list = { type: "list", total: 22, files: [file, { ...file, name: "dir", kind: "folder" }] }
assert.equal(parse({ type: "ready" }).type, "ready")
assert.equal(parse({ type: "state", downloads: true, trash: false }).trash, false)
assert.deepEqual(Array.from(protocol.fanNames(parse(list).files)), [name, "dir/"])
assert.equal(protocol.parse("{"), null)
for (const bad of [null, {}, { type: "state", trash: 1 }, { ...list, total: 1 },
                   { ...list, files: Array(11).fill(file) }]) assert.equal(parse(bad), null)
for (const bad of ["", "..", ".hidden", "../x", "a/b", "a\0b"])
  assert.equal(parse({ ...list, files: [{ ...file, name: bad }] }), null)
