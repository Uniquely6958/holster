use crate::{db::Database, ui};
use std::{fs, io::Read, path::PathBuf, sync::mpsc::SyncSender};
use tiny_http::{Header, Request, Response, Server, StatusCode};
use url::form_urlencoded;

const PREVIEW_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' data:; style-src 'unsafe-inline' data:; img-src data: blob:; media-src data: blob:; font-src data:; connect-src 'none'; frame-src 'none'; worker-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'; frame-ancestors 'self'";
const SESSION_COOKIE: &str = "holster_session";
const SESSION_COOKIE_ATTRIBUTES: &str = "; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000";

pub fn serve(
    server: Server,
    database: Database,
    archive_sender: SyncSender<i64>,
    archive_dir: PathBuf,
    registration_enabled: bool,
    hide_sidebar: bool,
) {
    for request in server.incoming_requests() {
        if let Err(error) = handle(
            request,
            &database,
            &archive_sender,
            &archive_dir,
            registration_enabled,
            hide_sidebar,
        ) {
            eprintln!("request failed: {error}");
        }
    }
}

fn handle(
    mut request: Request,
    database: &Database,
    archive_sender: &SyncSender<i64>,
    archive_dir: &PathBuf,
    registration_enabled: bool,
    hide_sidebar: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let method = request.method().as_str().to_owned();
    let request_url = request.url().to_owned();
    let (path, query) = request_url.split_once('?').unwrap_or((&request_url, ""));
    let session_token = cookie_value(&request, SESSION_COOKIE);

    if method == "GET" && path == "/style.css" {
        let response = Response::from_string(ui::STYLESHEET)
            .with_header(header("Content-Type", "text/css; charset=utf-8"));
        request.respond(response)?;
        return Ok(());
    }

    if method == "GET" && path == "/title-lookup.js" {
        let response = Response::from_string(ui::TITLE_LOOKUP_SCRIPT)
            .with_header(header("Content-Type", "text/javascript; charset=utf-8"))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("X-Content-Type-Options", "nosniff"));
        request.respond(response)?;
        return Ok(());
    }

    if method == "GET" && path == "/tag-picker.js" {
        let response = Response::from_string(ui::TAG_PICKER_SCRIPT)
            .with_header(header("Content-Type", "text/javascript; charset=utf-8"))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("X-Content-Type-Options", "nosniff"));
        request.respond(response)?;
        return Ok(());
    }

    if method == "GET" && path == "/sidebar.js" {
        let response = Response::from_string(ui::SIDEBAR_SCRIPT)
            .with_header(header("Content-Type", "text/javascript; charset=utf-8"))
            .with_header(header("Cache-Control", "no-store"))
            .with_header(header("X-Content-Type-Options", "nosniff"));
        request.respond(response)?;
        return Ok(());
    }

    if method == "GET" && path == "/login" {
        if session_user(database, session_token.as_deref())?.is_some() {
            request.respond(redirect("/"))?;
        } else {
            request.respond(ui::html_response(ui::render_login(
                None,
                registration_enabled,
            )))?;
        }
        return Ok(());
    }

    if method == "POST" && path == "/login" {
        let fields = read_form(&mut request)?;
        let username = field(&fields, "username").unwrap_or_default();
        let password = field(&fields, "password").unwrap_or_default();
        if let Some(user_id) = database.authenticate_user(username, password)? {
            let token = database.create_session(user_id)?;
            request.respond(redirect_with_cookie(
                "/",
                &format!("{SESSION_COOKIE}={token}{SESSION_COOKIE_ATTRIBUTES}"),
            ))?;
        } else {
            request.respond(
                ui::html_response(ui::render_login(
                    Some("Invalid username or password."),
                    registration_enabled,
                ))
                .with_status_code(StatusCode(401)),
            )?;
        }
        return Ok(());
    }

    if method == "GET" && path == "/register" {
        if !registration_enabled {
            request.respond(ui::html_error(StatusCode(404), "Not found"))?;
            return Ok(());
        }
        if session_user(database, session_token.as_deref())?.is_some() {
            request.respond(redirect("/"))?;
        } else {
            request.respond(ui::html_response(ui::render_register(None)))?;
        }
        return Ok(());
    }

    if method == "POST" && path == "/register" {
        if !registration_enabled {
            request.respond(ui::html_error(StatusCode(404), "Not found"))?;
            return Ok(());
        }
        let fields = read_form(&mut request)?;
        let username = field(&fields, "username").unwrap_or_default();
        let password = field(&fields, "password").unwrap_or_default();
        match database.register_user(username, password) {
            Ok(user_id) => {
                let token = database.create_session(user_id)?;
                request.respond(redirect_with_cookie(
                    "/",
                    &format!("{SESSION_COOKIE}={token}{SESSION_COOKIE_ATTRIBUTES}"),
                ))?;
            }
            Err(error) => {
                let response = ui::html_response(ui::render_register(Some(&error.to_string())))
                    .with_status_code(StatusCode(400));
                request.respond(response)?;
            }
        }
        return Ok(());
    }

    if method == "POST" && path == "/logout" {
        if let Some(token) = session_token.as_deref() {
            database.revoke_session(token)?;
        }
        request.respond(redirect_with_cookie(
            "/login",
            &format!("{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"),
        ))?;
        return Ok(());
    }

    let Some(user_id) = session_user(database, session_token.as_deref())? else {
        request.respond(redirect("/login"))?;
        return Ok(());
    };

    if method == "GET" && path == "/" {
        request.respond(redirect("/links"))?;
        return Ok(());
    }

    let username = database.username(user_id)?.unwrap_or_default();

    if method == "GET" && path == "/new" {
        let quick_links = database.search(user_id, None, None)?;
        let tags = database.tags(user_id)?;
        let page = ui::render_new_link_page(&username, &quick_links, &tags, !hide_sidebar);
        request.respond(ui::html_response(page))?;
        return Ok(());
    }

    if method == "GET" && path == "/links" {
        let params = form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect::<Vec<_>>();
        let search = params
            .iter()
            .find(|(key, _)| key == "q")
            .map(|(_, value)| value.as_str());
        let tag_id = params
            .iter()
            .find(|(key, _)| key == "tag")
            .and_then(|(_, value)| value.parse::<i64>().ok());
        let links = database.search(user_id, search, tag_id)?;
        let quick_links = database.search(user_id, None, None)?;
        let tags = database.tags(user_id)?;
        let page = ui::render_links_page(
            database,
            user_id,
            &username,
            &links,
            &quick_links,
            &tags,
            search.unwrap_or(""),
            tag_id,
            !hide_sidebar,
        )?;
        request.respond(ui::html_response(page))?;
        return Ok(());
    }

    if method == "GET" && path == "/tags" {
        let quick_links = database.search(user_id, None, None)?;
        let tags = database.tags(user_id)?;
        let page = ui::render_tags_page(&username, &quick_links, &tags, !hide_sidebar);
        request.respond(ui::html_response(page))?;
        return Ok(());
    }

    if method == "POST" && path == "/links" {
        let fields = read_form(&mut request)?;
        let url = field(&fields, "url").unwrap_or_default();
        let title = field(&fields, "title");
        let link_id = match database.add_link(user_id, url, title) {
            Ok(id) => id,
            Err(error) => {
                let message = if is_unique_constraint(&error) {
                    "That URL is already saved. You can view your saved links or try another URL."
                        .to_owned()
                } else {
                    format!("Could not save link: {error}")
                };
                let quick_links = database.search(user_id, None, None)?;
                let tags = database.tags(user_id)?;
                request.respond(
                    ui::html_response(ui::render_link_error_page(
                        &username,
                        &quick_links,
                        &tags,
                        !hide_sidebar,
                        &message,
                    ))
                    .with_status_code(StatusCode(400)),
                )?;
                return Ok(());
            }
        };
        for (key, value) in &fields {
            if key == "tag_id" {
                if let Ok(tag_id) = value.parse::<i64>() {
                    database.assign_tag(user_id, link_id, tag_id)?;
                }
            }
        }
        let new_tag_names = fields
            .iter()
            .filter(|(key, _)| key == "new_tag")
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>();
        let new_tag_parents = fields
            .iter()
            .filter(|(key, _)| key == "new_tag_parent")
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>();
        for (name, parent) in new_tag_names.iter().zip(new_tag_parents) {
            let parent_id = if parent.is_empty() {
                None
            } else {
                match parent.parse::<i64>() {
                    Ok(id) => Some(id),
                    Err(error) => {
                        request.respond(ui::html_error(
                            StatusCode(400),
                            &format!("Invalid tag parent: {error}"),
                        ))?;
                        return Ok(());
                    }
                }
            };
            let tag_id = match database.get_or_create_tag(user_id, name, parent_id) {
                Ok(id) => id,
                Err(error) => {
                    request.respond(ui::html_error(
                        StatusCode(400),
                        &format!("Could not create tag: {error}"),
                    ))?;
                    return Ok(());
                }
            };
            database.assign_tag(user_id, link_id, tag_id)?;
        }
        if fields
            .iter()
            .any(|(key, value)| key == "archive" && value == "on")
        {
            queue_archive(link_id, database, archive_sender)?;
        }
        request.respond(redirect("/links"))?;
        return Ok(());
    }

    if method == "POST" && path == "/tags" {
        let fields = read_form(&mut request)?;
        let name = field(&fields, "name").unwrap_or_default();
        let parent_id = field(&fields, "parent_id").and_then(|value| value.parse::<i64>().ok());
        match database.create_tag(user_id, name, parent_id) {
            Ok(_) => request.respond(redirect("/tags"))?,
            Err(error) => request.respond(ui::html_error(
                StatusCode(400),
                &format!("Could not create tag: {error}"),
            ))?,
        }
        return Ok(());
    }

    let segments = path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    if method == "POST" && segments.len() == 3 && segments[0] == "links" && segments[2] == "title" {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            let fields = read_form(&mut request)?;
            if database.get_link(user_id, link_id)?.is_some() {
                match database.update_title(user_id, link_id, field(&fields, "title").unwrap_or(""))
                {
                    Ok(()) => request.respond(redirect("/links"))?,
                    Err(error) => request.respond(ui::html_error(
                        StatusCode(400),
                        &format!("Could not update title: {error}"),
                    ))?,
                }
            } else {
                request.respond(ui::html_error(StatusCode(404), "Link not found"))?;
            }
        } else {
            request.respond(ui::html_error(StatusCode(404), "Link not found"))?;
        }
        return Ok(());
    }

    if method == "POST" && segments.len() == 3 && segments[0] == "links" && segments[2] == "archive"
    {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            if database.get_link(user_id, link_id)?.is_some() {
                queue_archive(link_id, database, archive_sender)?;
                request.respond(redirect("/links"))?;
            } else {
                request.respond(ui::html_error(StatusCode(404), "Link not found"))?;
            }
        } else {
            request.respond(ui::html_error(StatusCode(404), "Link not found"))?;
        }
        return Ok(());
    }

    if method == "GET" && segments.len() == 2 && segments[0] == "archive" {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            if let Some(link) = database.get_link(user_id, link_id)? {
                let quick_links = database.search(user_id, None, None)?;
                let tags = database.tags(user_id)?;
                request.respond(ui::html_response(ui::render_archive_preview(
                    &link,
                    &username,
                    &quick_links,
                    &tags,
                    !hide_sidebar,
                )))?;
            } else {
                request.respond(ui::html_error(StatusCode(404), "Link not found"))?;
            }
        } else {
            request.respond(ui::html_error(StatusCode(404), "Link not found"))?;
        }
        return Ok(());
    }

    if method == "GET"
        && segments.len() == 3
        && segments[0] == "archive"
        && segments[2] == "content"
    {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            if let Some(link) = database.get_link(user_id, link_id)? {
                if let Some(relative) = link.archive_path.as_deref() {
                    if let Some(content) = read_archive(archive_dir, relative) {
                        let response = Response::from_data(content)
                            .with_header(header("Content-Type", "text/html; charset=utf-8"))
                            .with_header(header("Content-Security-Policy", PREVIEW_CSP))
                            .with_header(header("X-Content-Type-Options", "nosniff"))
                            .with_header(header("Referrer-Policy", "no-referrer"))
                            .with_header(header("Cache-Control", "no-store"));
                        request.respond(response)?;
                        return Ok(());
                    }
                }
            }
        }
        request.respond(ui::html_error(StatusCode(404), "Snapshot not found"))?;
        return Ok(());
    }

    request.respond(ui::html_error(StatusCode(404), "Not found"))?;
    Ok(())
}

fn session_user(database: &Database, token: Option<&str>) -> Result<Option<i64>, rusqlite::Error> {
    match token {
        Some(token) => database.user_for_session(token),
        None => Ok(None),
    }
}

fn is_unique_constraint(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(code, _)
            if code.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

fn cookie_value(request: &Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Cookie"))?
        .value
        .as_str()
        .split(';')
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(cookie_name, _)| *cookie_name == name)
        .map(|(_, value)| value.to_owned())
}

fn read_archive(directory: &PathBuf, relative: &str) -> Option<Vec<u8>> {
    let path = std::path::Path::new(relative);
    if path
        .components()
        .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return None;
    }
    fs::read(directory.join(path)).ok()
}

fn queue_archive(
    link_id: i64,
    database: &Database,
    sender: &SyncSender<i64>,
) -> Result<(), Box<dyn std::error::Error>> {
    database.set_archive_status(link_id, "queued", None)?;
    if sender.try_send(link_id).is_err() {
        database.set_archive_status(link_id, "failed", None)?;
    }
    Ok(())
}

fn read_form(request: &mut Request) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let mut body = String::new();
    request
        .as_reader()
        .take(64 * 1024)
        .read_to_string(&mut body)?;
    Ok(form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect())
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("static response header")
}

fn redirect(location: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(String::new())
        .with_status_code(StatusCode(303))
        .with_header(header("Location", location))
}

fn redirect_with_cookie(location: &str, cookie: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    redirect(location).with_header(header("Set-Cookie", cookie))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_policy_sandboxes_scripts_and_disables_network_apis() {
        assert!(PREVIEW_CSP.contains("sandbox allow-scripts"));
        assert!(PREVIEW_CSP.contains("connect-src 'none'"));
        assert!(PREVIEW_CSP.contains("navigate-to 'none'"));
    }

    #[test]
    fn archive_paths_cannot_escape_the_archive_directory() {
        let directory = std::env::temp_dir();
        assert!(read_archive(&directory, "../outside.html").is_none());
        assert!(read_archive(&directory, "/etc/passwd").is_none());
    }

    #[test]
    fn duplicate_link_constraint_is_recognized_for_friendly_feedback() {
        let database = Database::in_memory().unwrap();
        let owner_id = database
            .register_user("duplicate", "correct horse battery staple")
            .unwrap();
        database
            .add_link(owner_id, "https://example.com/saved", None)
            .unwrap();
        let error = database
            .add_link(owner_id, "https://example.com/saved#fragment", None)
            .unwrap_err();

        assert!(is_unique_constraint(&error));
    }
}
