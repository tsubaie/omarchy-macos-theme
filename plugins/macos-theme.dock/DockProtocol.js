// Only accept complete messages. The folder suffix is the same one ls -p
// supplies to the existing fan, never part of a file name.
function parse(line) {
  var msg
  try { msg = JSON.parse(line) } catch (e) { return null }
  if (!msg) return null
  if (msg.type === "ready") return msg
  if (msg.type === "state" && typeof msg.downloads === "boolean" && typeof msg.trash === "boolean") return msg
  if (msg.type !== "list" || !Array.isArray(msg.files) || msg.files.length > 10 ||
      !Number.isSafeInteger(msg.total) || msg.total < msg.files.length) return null
  for (var i = 0; i < msg.files.length; i++) {
    var file = msg.files[i]
    if (!file || typeof file.name !== "string" || !file.name || /^[.]|[\/\0]/.test(file.name) ||
        (file.kind !== "file" && file.kind !== "folder") || typeof file.mime !== "string" ||
        !Number.isFinite(file.size) || file.size < 0 || !Number.isFinite(file.modified)) return null
  }
  return msg
}

function fanNames(files) {
  return files.map(function(file) { return file.name + (file.kind === "folder" ? "/" : "") })
}
