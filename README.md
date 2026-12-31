# Holster

Holster is a small, self-hosted link library. Links are stored in SQLite as soon as they are submitted. Titles can be edited, tags form a hierarchy, title search uses SQLite FTS5, and an optional Monolith process can save a self-contained HTML snapshot. When a title is left blank, the browser tries to read it from the linked page; this works only for sites that allow cross-origin browser requests. If the site blocks access, the URL is used as the title.

## Requirements

- Rust and Cargo to build the application.
- Monolith to capture snapshots. Native installs can put it on `PATH` or set `MONOLITH_BIN`.
- Docker is optional; the image builds the app and Monolith together.

## Run natively

```sh
cargo build --release
HOLSTER_DATA="$HOME/.local/share/holster" ./target/release/holster
```

Holster listens on `127.0.0.1:8080` by default. Configuration is through environment variables:

| Variable | Default | Purpose |
| --- | --- | --- |
| `HOLSTER_DATA` | `./data` | Directory containing `holster.sqlite3` and the `archives/` directory. |
| `HOLSTER_ADDR` | `127.0.0.1:8080` | HTTP listen address. |
| `MONOLITH_BIN` | `monolith` | Monolith executable used for snapshots. |
| `HOLSTER_CONFIG` | `$HOME/.config/holster.conf` | Configuration file path; overridden by the `-c <path>` command-line option. |

Create an account at `/register` on first run, then sign in at `/login`. Each account has its own links and tags; routes for editing and viewing archived snapshots enforce ownership. Passwords are stored as salted PBKDF2-HMAC-SHA-256 hashes, and session cookies are HTTP-only and same-site. The first account created after upgrading takes ownership of existing links and tags so existing data remains available.

After signing in, use the top tabs to add a link, browse all links, or manage tags. On the add-link page, choose existing tags from the suggestions or enter new tags; new tags can optionally be assigned a parent. The left quick-access dropdowns link to saved links and tag-filtered views.

Registration is enabled by default. To disable new account creation, add `disable_registration = true` to the config file. The quick-access sidebar is shown by default; add `hide_sidebar = true` to hide it. For example:

```ini
disable_registration = true
hide_sidebar = true
```

The default config path is `$HOME/.config/holster.conf`; pass `-c /path/to/holster.conf` to select another file. If the file does not exist, defaults are used. The Docker image sets `HOLSTER_CONFIG=/data/holster.conf`, so place the config in the mounted data volume to configure the container.

The default listener is loopback-only. For access from other machines, use HTTPS through a trusted reverse proxy; the built-in server does not terminate TLS.

## Run with Docker

The image includes Monolith and stores all durable data under `/data`:

```sh
docker build -t holster .
docker run --name holster --restart unless-stopped \
  -p 127.0.0.1:8080:8080 \
  -v holster-data:/data \
  holster
```

The container listens on port `8080`; the example publishes it only on the host's loopback interface. The named volume preserves the SQLite database and archives across container replacement.

## Data and backups

Back up the entire data directory as one unit. It contains the SQLite database, its WAL files while the service is running, and saved HTML snapshots. For a consistent backup, stop Holster first, copy the data directory, then restart it. Restore by stopping the service and replacing the complete data directory with the backup.

## Snapshots and isolation

Capturing a link is optional. Holster runs Monolith in a background worker; a failed capture does not remove the saved link. Native installs need a separately installed Monolith executable. The in-app snapshot view permits captured scripts to run inside a sandboxed, opaque-origin document. Its Content Security Policy blocks common script network APIs (`fetch`, XHR, WebSocket, EventSource, and beacons), remote resources, forms, workers, and embedded frames. The iframe sandbox also blocks popups and top-level navigation.

This is a browser-enforced best-effort restriction, not an absolute network isolation boundary. Browser support for navigation restrictions varies, and a compromised browser or browser bug is outside the policy's protection. Pages that require remote APIs or non-embedded resources may be incomplete offline. Do not treat snapshots as trusted content.

## Development

```sh
cargo test
cargo run
```

Holster is licensed under GPL-3.0-only; see [LICENSE](LICENSE).# holster
Self hosted archiving system
