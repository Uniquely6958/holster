use holster::{archive, config, db::Database, http};
use std::{env, error::Error, fs, path::PathBuf, sync::mpsc};
use tiny_http::Server;

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let config_path = config::config_path(
        env::args_os().skip(1),
        env::var_os("HOLSTER_CONFIG"),
        env::var_os("HOME"),
    )?;
    let app_config = config::AppConfig::load(&config_path)?;
    let data_dir = PathBuf::from(env::var("HOLSTER_DATA").unwrap_or_else(|_| "./data".into()));
    let address = env::var("HOLSTER_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let monolith = env::var("MONOLITH_BIN").unwrap_or_else(|_| "monolith".into());
    let archive_dir = data_dir.join("archives");
    fs::create_dir_all(&archive_dir)?;

    let database_path = data_dir.join("holster.sqlite3");
    let database = Database::open(&database_path)?;
    let (sender, receiver) = mpsc::sync_channel(8);
    archive::start_worker(receiver, database_path, archive_dir.clone(), monolith);

    let server = Server::http(&address)?;
    eprintln!("Holster listening on http://{address}");
    eprintln!(
        "Registration is {}",
        if app_config.disable_registration {
            "disabled"
        } else {
            "enabled"
        }
    );
    http::serve(
        server,
        database,
        sender,
        archive_dir,
        !app_config.disable_registration,
        app_config.hide_sidebar,
    );
    Ok(())
}
