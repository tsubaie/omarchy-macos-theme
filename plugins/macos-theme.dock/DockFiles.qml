import QtQuick
import Quickshell
import Quickshell.Io
import "DockProtocol.js" as Protocol

Item {
  id: root
  required property bool active
  property bool ready: false
  property bool downloads: false
  property bool trash: false
  signal listed(int total, var names)

  function requestList() { helper.write("list\n") }
  function syncVisibility() {
    if (ready) helper.write(active ? "show\n" : "hide\n")
  }
  onActiveChanged: syncVisibility()

  Process {
    id: helper
    // A missing optional helper should exit quietly, including on first install.
    command: ["sh", "-c", 'test -x "$1" && test "$1" -ef "$2" && exec "$1"', "sh",
              Quickshell.env("HOME") + "/.local/bin/omarchy-macos-dock-helper",
              (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config")
                + "/omarchy/plugins/macos-theme.dock/dock-helper"]
    stdinEnabled: true
    running: true
    onExited: root.ready = false
    stdout: SplitParser {
      onRead: function(line) {
        var msg = Protocol.parse(line)
        if (!msg) {
          root.ready = false
          helper.running = false
        } else if (msg.type === "ready") {
          root.ready = true
          root.syncVisibility()
        } else if (msg.type === "state") {
          root.downloads = msg.downloads
          root.trash = msg.trash
        } else {
          root.listed(msg.total, Protocol.fanNames(msg.files))
        }
      }
    }
  }
}
