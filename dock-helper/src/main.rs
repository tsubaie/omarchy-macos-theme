use inotify::{EventMask, Inotify, WatchMask};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::thread;
use std::time::UNIX_EPOCH;

enum Message {
    Changed,
    Command(String),
    Stop,
}

// Watch the nearest existing ancestor until the folder appears (Trash is
// often created on first use). Re-arm after removal or a rename.
fn watch(path: &Path, tx: &SyncSender<Message>) -> io::Result<()> {
    let mut buffer = [0; 8192];
    loop {
        let mut notify = Inotify::init()?;
        let mut dir = path;
        let mask = WatchMask::CREATE | WatchMask::DELETE | WatchMask::MOVED_FROM
            | WatchMask::MOVED_TO | WatchMask::MOVE_SELF | WatchMask::DELETE_SELF
            | WatchMask::ONLYDIR;
        loop {
            match notify.watches().add(dir, mask) {
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    dir = dir.parent().ok_or(e)?;
                }
                Err(e) => return Err(e),
            }
        }
        let next = path.strip_prefix(dir).unwrap().components().next();
        // Close the race between a failed add and watching the parent.
        if next.is_some_and(|part| dir.join(part).is_dir()) {
            continue;
        }
        if tx.send(Message::Changed).is_err() {
            return Ok(());
        }
        loop {
            let mut rearm = false;
            for event in notify.read_events_blocking(&mut buffer)? {
                if event.mask.intersects(EventMask::IGNORED | EventMask::MOVE_SELF
                    | EventMask::DELETE_SELF | EventMask::Q_OVERFLOW)
                    || next.is_some_and(|part| event.name == Some(part.as_os_str()))
                {
                    rearm = true;
                }
            }
            if rearm {
                break;
            }
            if next.is_none() && tx.send(Message::Changed).is_err() {
                return Ok(());
            }
        }
    }
}

fn entries(dir: &Path, hidden: bool) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(move |entry| hidden || !entry.file_name().as_encoded_bytes().starts_with(b"."))
}

fn listing(dir: &Path) -> Value {
    let mut newest = Vec::with_capacity(11);
    let mut total = 0;
    for entry in entries(dir, false) {
        total += 1;
        // Never open a lossy replacement for a non-UTF-8 name.
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let index = newest.partition_point(|(time, other, _)| {
            *time > modified || (*time == modified && other < &name)
        });
        if index < 10 {
            newest.insert(index, (modified, name, meta));
            newest.truncate(10);
        }
    }
    let files: Vec<_> = newest.into_iter().map(|(time, name, meta)| {
        let folder = meta.is_dir();
        let mime = if folder {
            "inode/directory"
        } else {
            mime_guess::from_path(&name).first_raw().unwrap_or("application/octet-stream")
        };
        json!({
            "name": name, "kind": if folder { "folder" } else { "file" },
            "mime": mime, "size": meta.len(),
            "modified": time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
        })
    }).collect();
    json!({"type": "list", "total": total, "files": files})
}

fn main() -> io::Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").expect("HOME required"));
    let downloads = home.join("Downloads");
    let trash = home.join(".local/share/Trash/files");
    let (tx, rx) = sync_channel(8);
    for path in [downloads.clone(), trash.clone()] {
        let sender = tx.clone();
        thread::spawn(move || {
            if let Err(e) = watch(&path, &sender) {
                eprintln!("{}: {e}", path.display());
                let _ = sender.send(Message::Stop);
            }
        });
    }
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(Message::Command(line)).is_err() {
                return;
            }
        }
        let _ = tx.send(Message::Stop);
    });

    let mut out = io::stdout().lock();
    writeln!(out, "{}", json!({"type": "ready"}))?;
    out.flush()?;
    let mut visible = false;
    for message in rx {
        let response = match message {
            Message::Stop => break,
            Message::Command(cmd) if cmd == "list" => listing(&downloads),
            Message::Command(cmd) if cmd == "show" => {
                visible = true;
                state(&downloads, &trash)
            }
            Message::Command(_) => {
                visible = false;
                continue;
            }
            Message::Changed if visible => state(&downloads, &trash),
            Message::Changed => continue,
        };
        writeln!(out, "{response}")?;
        out.flush()?;
    }
    Ok(())
}

fn state(downloads: &Path, trash: &Path) -> Value {
    json!({
        "type": "state",
        "downloads": entries(downloads, false).next().is_some(),
        "trash": entries(trash, true).next().is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dock-helper-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn names_are_data_and_hidden_files_only_count_in_trash() {
        let dir = fixture("names");
        fs::write(dir.join(".hidden"), "secret").unwrap();
        assert_eq!(state(&dir, &dir), json!({
            "type": "state", "downloads": false, "trash": true
        }));
        let name = "<b>\n\"$(date).pdf";
        fs::write(dir.join(name), "pdf").unwrap();
        fs::create_dir(dir.join("folder")).unwrap();
        let result = listing(&dir);
        assert_eq!(result["total"], 2);
        assert_eq!(result.to_string().lines().count(), 1);
        let files = result["files"].as_array().unwrap();
        let file = files.iter().find(|f| f["name"] == name).unwrap();
        assert_eq!(file["kind"], "file");
        assert_eq!(file["size"], 3);
        assert_eq!(file["mime"], "application/pdf");
        assert!(file["modified"].is_number());
        assert!(files.iter().any(|f| f["kind"] == "folder" && f["mime"] == "inode/directory"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn newest_ten_with_full_count() {
        let dir = fixture("newest");
        for n in 0..13 {
            let file = fs::File::create(dir.join(n.to_string())).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(n)).unwrap();
        }
        let result = listing(&dir);
        assert_eq!(result["total"], 13);
        assert_eq!(result["files"].as_array().unwrap().len(), 10);
        assert_eq!(result["files"][0]["name"], "12");
        assert_eq!(result["files"][9]["name"], "3");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn watch_missing_and_recreated_directory() {
        let dir = fixture("watch");
        let path = dir.join("Downloads");
        let watched = path.clone();
        let (tx, rx) = sync_channel(8);
        let watcher = thread::spawn(move || watch(&watched, &tx).unwrap());
        let changed = || assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)),
            Ok(Message::Changed)
        ));
        changed();
        fs::create_dir(&path).unwrap();
        changed();
        fs::remove_dir(&path).unwrap();
        changed();
        fs::create_dir(&path).unwrap();
        changed();
        fs::write(path.join("one"), "").unwrap();
        changed();
        drop(rx);
        fs::remove_dir_all(dir).unwrap();
        watcher.join().unwrap();
    }
}
