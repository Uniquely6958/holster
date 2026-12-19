use crate::db::Database;
use std::{fs, path::PathBuf, process::Command, sync::mpsc::Receiver, thread};

pub fn start_worker(
    receiver: Receiver<i64>,
    database_path: PathBuf,
    archive_dir: PathBuf,
    monolith: String,
) {
    thread::spawn(move || {
        let database = match Database::open(database_path) {
            Ok(database) => database,
            Err(error) => {
                eprintln!("archive worker could not open database: {error}");
                return;
            }
        };
        while let Ok(link_id) = receiver.recv() {
            if let Err(error) = capture(&database, &archive_dir, &monolith, link_id) {
                eprintln!("archive capture for link {link_id} failed: {error}");
                let _ = database.set_archive_status(link_id, "failed", None);
            }
        }
    });
}

fn capture(
    database: &Database,
    archive_dir: &PathBuf,
    monolith: &str,
    link_id: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(link) = database.get_link_for_archive(link_id)? else {
        return Ok(());
    };
    database.set_archive_status(link_id, "running", None)?;

    let final_name = format!("{link_id}.html");
    let final_path = archive_dir.join(&final_name);
    let temporary_path = archive_dir.join(format!(".{link_id}.tmp.html"));
    if temporary_path.exists() {
        fs::remove_file(&temporary_path)?;
    }

    let result = Command::new(monolith)
        .arg("--output")
        .arg(&temporary_path)
        .arg(&link.url)
        .output()?;

    if !result.status.success() || !temporary_path.is_file() {
        let detail = String::from_utf8_lossy(&result.stderr);
        let _ = fs::remove_file(&temporary_path);
        return Err(format!("Monolith exited with {}: {}", result.status, detail.trim()).into());
    }

    fs::rename(&temporary_path, &final_path)?;
    database.set_archive_status(link_id, "ready", Some(&final_name))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_status_moves_to_ready_when_capture_creates_output() {
        let directory =
            std::env::temp_dir().join(format!("holster-archive-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let db_path = directory.join("test.sqlite3");
        let database = Database::open(&db_path).unwrap();
        let owner_id = database
            .register_user("archive", "correct horse battery staple")
            .unwrap();
        let link_id = database
            .add_link(owner_id, "https://example.com", Some("Example"))
            .unwrap();
        let executable = directory.join("monolith-stub.sh");
        fs::write(&executable, "#!/bin/sh\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--output\" ]; then shift; printf '<html>saved</html>' > \"$1\"; exit 0; fi\n  shift\ndone\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        }
        capture(&database, &directory, executable.to_str().unwrap(), link_id).unwrap();
        let link = database.get_link(owner_id, link_id).unwrap().unwrap();
        assert_eq!(link.archive_status, "ready");
        assert_eq!(
            fs::read_to_string(directory.join("1.html")).unwrap(),
            "<html>saved</html>"
        );
        let _ = fs::remove_dir_all(directory);
    }
}
