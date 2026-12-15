use crate::db::{Database, Link, Tag};
use std::{fs, io::Read, path::PathBuf, sync::mpsc::SyncSender};
use tiny_http::{Header, Request, Response, Server, StatusCode};
use url::form_urlencoded;

const PAGE_START: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Holster</title><link rel=\"stylesheet\" href=\"/style.css\"></head><body><header><a class=\"wordmark\" href=\"/\">holster</a><span>Personal link archive</span></header><main>";
const PAGE_END: &str = "</main></body></html>";
const PREVIEW_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' data:; style-src 'unsafe-inline' data:; img-src data: blob:; media-src data: blob:; font-src data:; connect-src 'none'; frame-src 'none'; worker-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'; navigate-to 'none'; frame-ancestors 'self'";

pub fn serve(server: Server, database: Database, archive_sender: SyncSender<i64>, archive_dir: PathBuf) {
    for request in server.incoming_requests() {
        if let Err(error) = handle(request, &database, &archive_sender, &archive_dir) {
            eprintln!("request failed: {error}");
        }
    }
}

fn handle(
    mut request: Request,
    database: &Database,
    archive_sender: &SyncSender<i64>,
    archive_dir: &PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    let method = request.method().as_str().to_owned();
    let request_url = request.url().to_owned();
    let (path, query) = request_url.split_once('?').unwrap_or((&request_url, ""));

    if method == "GET" && path == "/style.css" {
        let response = Response::from_string(include_str!("../static/style.css"))
            .with_header(header("Content-Type", "text/css; charset=utf-8"));
        request.respond(response)?;
        return Ok(());
    }

    if method == "GET" && path == "/" {
        let params = form_urlencoded::parse(query.as_bytes()).into_owned().collect::<Vec<_>>();
        let search = params.iter().find(|(key, _)| key == "q").map(|(_, value)| value.as_str());
        let tag_id = params
            .iter()
            .find(|(key, _)| key == "tag")
            .and_then(|(_, value)| value.parse::<i64>().ok());
            let links = database.search(search, tag_id)?;
        let tags = database.tags()?;
        let page = render_home(database, &links, &tags, search.unwrap_or(""), tag_id)?;
        request.respond(html_response(page))?;
        return Ok(());
    }

    if method == "POST" && path == "/links" {
        let fields = read_form(&mut request)?;
        let url = field(&fields, "url").unwrap_or_default();
        let title = field(&fields, "title");
        let link_id = match database.add_link(url, title) {
            Ok(id) => id,
            Err(error) => {
                request.respond(html_error(StatusCode(400), &format!("Could not save link: {error}")))?;
                return Ok(());
            }
        };
        for (key, value) in &fields {
            if key == "tag_id" {
                if let Ok(tag_id) = value.parse::<i64>() {
                    database.assign_tag(link_id, tag_id)?;
                }
            }
        }
        if fields.iter().any(|(key, value)| key == "archive" && value == "on") {
            queue_archive(link_id, database, archive_sender)?;
        }
        request.respond(redirect("/"))?;
        return Ok(());
    }

    if method == "POST" && path == "/tags" {
        let fields = read_form(&mut request)?;
        let name = field(&fields, "name").unwrap_or_default();
        let parent_id = field(&fields, "parent_id").and_then(|value| value.parse::<i64>().ok());
        match database.create_tag(name, parent_id) {
            Ok(_) => request.respond(redirect("/"))?,
            Err(error) => request.respond(html_error(StatusCode(400), &format!("Could not create tag: {error}")))?,
        }
        return Ok(());
    }

    let segments = path.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>();
    if method == "POST" && segments.len() == 3 && segments[0] == "links" && segments[2] == "title" {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            let fields = read_form(&mut request)?;
            if database.get_link(link_id)?.is_some() {
                match database.update_title(link_id, field(&fields, "title").unwrap_or("")) {
                    Ok(()) => request.respond(redirect("/"))?,
                    Err(error) => request.respond(html_error(StatusCode(400), &format!("Could not update title: {error}")))?,
                }
            } else {
                request.respond(html_error(StatusCode(404), "Link not found"))?;
            }
        } else {
            request.respond(html_error(StatusCode(404), "Link not found"))?;
        }
        return Ok(());
    }

    if method == "POST" && segments.len() == 3 && segments[0] == "links" && segments[2] == "archive" {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            if database.get_link(link_id)?.is_some() {
                queue_archive(link_id, database, archive_sender)?;
                request.respond(redirect("/"))?;
            } else {
                request.respond(html_error(StatusCode(404), "Link not found"))?;
            }
        } else {
            request.respond(html_error(StatusCode(404), "Link not found"))?;
        }
        return Ok(());
    }

    if method == "GET" && segments.len() == 2 && segments[0] == "archive" {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            if let Some(link) = database.get_link(link_id)? {
                let page = format!(
                    "{PAGE_START}<div class=\"preview-head\"><a href=\"/\">&larr; Library</a><div><h1>{}</h1><a href=\"{}\" rel=\"noreferrer\">Original page</a></div></div><iframe class=\"snapshot\" title=\"Archived page\" sandbox=\"allow-scripts\" src=\"/archive/{}/content\"></iframe>{PAGE_END}",
                    escape(&link.title), escape(&link.url), link_id
                );
                request.respond(html_response(page))?;
            } else {
                request.respond(html_error(StatusCode(404), "Link not found"))?;
            }
        } else {
            request.respond(html_error(StatusCode(404), "Link not found"))?;
        }
        return Ok(());
    }

    if method == "GET" && segments.len() == 3 && segments[0] == "archive" && segments[2] == "content" {
        if let Ok(link_id) = segments[1].parse::<i64>() {
            if let Some(link) = database.get_link(link_id)? {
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
        request.respond(html_error(StatusCode(404), "Snapshot not found"))?;
        return Ok(());
    }

    request.respond(html_error(StatusCode(404), "Not found"))?;
    Ok(())
}

fn read_archive(directory: &PathBuf, relative: &str) -> Option<Vec<u8>> {
    let path = std::path::Path::new(relative);
    if path.components().any(|component| !matches!(component, std::path::Component::Normal(_))) {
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
    request.as_reader().take(64 * 1024).read_to_string(&mut body)?;
    Ok(form_urlencoded::parse(body.as_bytes()).into_owned().collect())
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

fn render_home(database: &Database, links: &[Link], tags: &[Tag], search: &str, selected_tag: Option<i64>) -> Result<String, Box<dyn std::error::Error>> {
    let mut page = String::from(PAGE_START);
    page.push_str("<section class=\"toolbar\"><form class=\"search\" method=\"get\" action=\"/\"><input name=\"q\" type=\"search\" placeholder=\"Search titles\" value=\"");
    page.push_str(&escape(search));
    page.push_str("\"><select name=\"tag\"><option value=\"\">All tags</option>");
    for tag in tags {
        let selected = if Some(tag.id) == selected_tag { " selected" } else { "" };
        let label = format!("{}{}", "\u{00a0}".repeat(tag_depth(tag, tags) * 2), tag.name);
        page.push_str(&format!("<option value=\"{}\"{}>{}</option>", tag.id, selected, escape(&label)));
    }
    page.push_str("</select><button type=\"submit\">Search</button></form></section>");

    page.push_str("<section class=\"add-link\"><h1>Save a link</h1><form method=\"post\" action=\"/links\"><div class=\"fields\"><input name=\"url\" type=\"url\" required placeholder=\"https://example.com/article\"><input name=\"title\" placeholder=\"Title (optional)\"><button type=\"submit\">Add link</button></div><div class=\"tag-picks\">");
    for tag in tags {
        let label = format!("{}{}", "\u{00a0}".repeat(tag_depth(tag, tags) * 2), tag.name);
        page.push_str(&format!("<label><input type=\"checkbox\" name=\"tag_id\" value=\"{}\">{}</label>", tag.id, escape(&label)));
    }
    page.push_str("</div><label class=\"archive-toggle\"><input type=\"checkbox\" name=\"archive\"> Capture an offline snapshot</label></form></section>");

    page.push_str("<section class=\"tag-create\"><details><summary>Manage tags</summary><form method=\"post\" action=\"/tags\"><input name=\"name\" required placeholder=\"New tag\"><select name=\"parent_id\"><option value=\"\">No parent</option>");
    for tag in tags {
        let label = format!("{}{}", "\u{00a0}".repeat(tag_depth(tag, tags) * 2), tag.name);
        page.push_str(&format!("<option value=\"{}\">{}</option>", tag.id, escape(&label)));
    }
    page.push_str("</select><button type=\"submit\">Create tag</button></form></details></section>");

    page.push_str(&format!("<section class=\"results\"><div class=\"results-head\"><h2>Library</h2><span>{} links</span></div>", links.len()));
    if links.is_empty() {
        page.push_str("<p class=\"empty\">No matching links.</p>");
    }
    for link in links {
        let tags_for_link = database
            .tags_for_link(link.id)?
            .iter()
            .map(|tag| tag_path(tag, tags))
            .collect::<Vec<_>>()
            .join(" / ");
        page.push_str(&format!("<article class=\"link-row\"><div class=\"link-main\"><h3><a href=\"{}\" rel=\"noreferrer\">{}</a></h3><a class=\"url\" href=\"{}\" rel=\"noreferrer\">{}</a><div class=\"row-tags\">{}</div></div><div class=\"row-actions\">", escape(&link.url), escape(&link.title), escape(&link.url), escape(&link.url), escape(&tags_for_link)));
        page.push_str(&format!("<details class=\"edit-title\"><summary>Edit title</summary><form method=\"post\" action=\"/links/{}/title\"><input name=\"title\" required value=\"{}\"><button type=\"submit\">Save</button></form></details>", link.id, escape(&link.title)));
        match link.archive_status.as_str() {
            "ready" => page.push_str(&format!("<a class=\"archive-link\" href=\"/archive/{}\">Snapshot</a>", link.id)),
            "queued" | "running" => page.push_str("<span class=\"status\">Capturing</span>"),
            "failed" => page.push_str("<span class=\"status failed\">Capture failed</span>"),
            _ => page.push_str(&format!("<form method=\"post\" action=\"/links/{}/archive\"><button class=\"quiet\" type=\"submit\">Capture</button></form>", link.id)),
        }
        page.push_str("</div></article>");
    }
    page.push_str("</section>");
    page.push_str(PAGE_END);
    Ok(page)
}

fn tag_depth(tag: &Tag, tags: &[Tag]) -> usize {
    let mut depth = 0;
    let mut parent_id = tag.parent_id;
    while let Some(id) = parent_id {
        depth += 1;
        parent_id = tags.iter().find(|candidate| candidate.id == id).and_then(|parent| parent.parent_id);
        if depth > tags.len() {
            break;
        }
    }
    depth
}

fn tag_path(tag: &Tag, tags: &[Tag]) -> String {
    let mut names = vec![tag.name.as_str()];
    let mut parent_id = tag.parent_id;
    while let Some(id) = parent_id {
        let Some(parent) = tags.iter().find(|candidate| candidate.id == id) else {
            break;
        };
        names.push(parent.name.as_str());
        parent_id = parent.parent_id;
        if names.len() > tags.len() {
            break;
        }
    }
    names.reverse();
    names.join(" / ")
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("static response header")
}

fn html_response(body: String) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(body)
        .with_header(header("Content-Type", "text/html; charset=utf-8"))
        .with_header(header("Content-Security-Policy", "default-src 'self'; style-src 'self'; img-src 'self' data:; form-action 'self'; frame-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'"))
}

fn html_error(status: StatusCode, message: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    html_response(format!("{PAGE_START}<p class=\"error\">{}</p>{PAGE_END}", escape(message)))
        .with_status_code(status)
}

fn redirect(location: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(String::new())
        .with_status_code(StatusCode(303))
        .with_header(header("Location", location))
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
}