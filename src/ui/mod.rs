use crate::db::{Database, Link, Tag};
use tiny_http::{Header, Response, StatusCode};

const PAGE_START: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Holster</title><link rel=\"stylesheet\" href=\"/style.css\"></head><body><header><a class=\"wordmark\" href=\"/\">holster</a><span>Personal link archive</span></header><main>";
const PAGE_START_SIGNED_IN: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Holster</title><link rel=\"stylesheet\" href=\"/style.css\"><script src=\"/title-lookup.js\" defer></script></head><body><header><a class=\"wordmark\" href=\"/\">holster</a><span>Personal link archive</span><div class=\"header-account\"><span>Signed in as <strong>{username}</strong></span><form method=\"post\" action=\"/logout\"><button class=\"quiet\" type=\"submit\">Sign out</button></form></div></header><main>";
const PAGE_END: &str = "</main></body></html>";
pub const STYLESHEET: &str = include_str!("style.css");
pub const TITLE_LOOKUP_SCRIPT: &str = include_str!("title-lookup.js");

pub fn render_login(message: Option<&str>, registration_enabled: bool) -> String {
    let mut page = String::from(PAGE_START);
    page.push_str("<section class=\"auth-panel\"><h1>Sign in</h1>");
    if let Some(message) = message {
        page.push_str(&format!("<p class=\"error\">{}</p>", escape(message)));
    }
    page.push_str("<form method=\"post\" action=\"/login\"><label>Username<input name=\"username\" autocomplete=\"username\" required minlength=\"3\" maxlength=\"32\"></label><label>Password<input name=\"password\" type=\"password\" autocomplete=\"current-password\" required></label><button type=\"submit\">Sign in</button></form>");
    if registration_enabled {
        page.push_str("<p>New to Holster? <a href=\"/register\">Create an account</a></p>");
    }
    page.push_str("</section>");
    page.push_str(PAGE_END);
    page
}

pub fn render_register(message: Option<&str>) -> String {
    let mut page = String::from(PAGE_START);
    page.push_str("<section class=\"auth-panel\"><h1>Create an account</h1>");
    if let Some(message) = message {
        page.push_str(&format!("<p class=\"error\">{}</p>", escape(message)));
    }
    page.push_str("<form method=\"post\" action=\"/register\"><label>Username<input name=\"username\" autocomplete=\"username\" required minlength=\"3\" maxlength=\"32\" pattern=\"[A-Za-z0-9_-]+\"><small>3-32 letters, numbers, underscores, or hyphens.</small></label><label>Password<input name=\"password\" type=\"password\" autocomplete=\"new-password\" required minlength=\"12\" maxlength=\"1024\"><small>At least 12 characters.</small></label><button type=\"submit\">Create account</button></form><p>Already have an account? <a href=\"/login\">Sign in</a></p></section>");
    page.push_str(PAGE_END);
    page
}

pub fn render_archive_preview(link: &Link) -> String {
    format!(
        "{PAGE_START}<div class=\"preview-head\"><a href=\"/\">&larr; Library</a><div><h1>{}</h1><a href=\"{}\" rel=\"noreferrer\">Original page</a></div></div><iframe class=\"snapshot\" title=\"Archived page\" sandbox=\"allow-scripts\" src=\"/archive/{}/content\"></iframe>{PAGE_END}",
        escape(&link.title),
        escape(&link.url),
        link.id
    )
}

pub fn render_home(
    database: &Database,
    owner_id: i64,
    username: &str,
    links: &[Link],
    tags: &[Tag],
    search: &str,
    selected_tag: Option<i64>,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut page = PAGE_START_SIGNED_IN.replace("{username}", &escape(username));
    page.push_str("<section class=\"toolbar\"><form class=\"search\" method=\"get\" action=\"/\"><input name=\"q\" type=\"search\" placeholder=\"Search titles\" value=\"");
    page.push_str(&escape(search));
    page.push_str("\"><select name=\"tag\"><option value=\"\">All tags</option>");
    for tag in tags {
        let selected = if Some(tag.id) == selected_tag {
            " selected"
        } else {
            ""
        };
        let label = format!(
            "{}{}",
            "\u{00a0}".repeat(tag_depth(tag, tags) * 2),
            tag.name
        );
        page.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            tag.id,
            selected,
            escape(&label)
        ));
    }
    page.push_str("</select><button type=\"submit\">Search</button></form></section>");

    page.push_str("<section class=\"add-link\"><h1>Save a link</h1><form id=\"add-link-form\" method=\"post\" action=\"/links\"><div class=\"fields\"><input id=\"link-url\" name=\"url\" type=\"url\" required placeholder=\"https://example.com/article\"><input id=\"link-title\" name=\"title\" placeholder=\"Title (optional)\"><button type=\"submit\">Add link</button></div><p class=\"title-lookup-help\">Leave the title blank to try automatic lookup. The site must allow browser access.</p><p id=\"title-lookup-status\" class=\"title-lookup-status\" aria-live=\"polite\"></p><div class=\"tag-picks\">");
    for tag in tags {
        let label = format!(
            "{}{}",
            "\u{00a0}".repeat(tag_depth(tag, tags) * 2),
            tag.name
        );
        page.push_str(&format!(
            "<label><input type=\"checkbox\" name=\"tag_id\" value=\"{}\">{}</label>",
            tag.id,
            escape(&label)
        ));
    }
    page.push_str("</div><label class=\"archive-toggle\"><input type=\"checkbox\" name=\"archive\"> Capture an offline snapshot</label></form></section>");

    page.push_str("<section class=\"tag-create\"><details><summary>Manage tags</summary><form method=\"post\" action=\"/tags\"><input name=\"name\" required placeholder=\"New tag\"><select name=\"parent_id\"><option value=\"\">No parent</option>");
    for tag in tags {
        let label = format!(
            "{}{}",
            "\u{00a0}".repeat(tag_depth(tag, tags) * 2),
            tag.name
        );
        page.push_str(&format!(
            "<option value=\"{}\">{}</option>",
            tag.id,
            escape(&label)
        ));
    }
    page.push_str(
        "</select><button type=\"submit\">Create tag</button></form></details></section>",
    );

    page.push_str(&format!("<section class=\"results\"><div class=\"results-head\"><h2>Library</h2><span>{} links</span></div>", links.len()));
    if links.is_empty() {
        page.push_str("<p class=\"empty\">No matching links.</p>");
    }
    for link in links {
        let tags_for_link = database
            .tags_for_link(owner_id, link.id)?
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

pub fn html_response(body: String) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(body)
        .with_header(header("Content-Type", "text/html; charset=utf-8"))
        .with_header(header("Cache-Control", "no-store"))
        .with_header(header("Content-Security-Policy", "default-src 'self'; style-src 'self'; connect-src http: https:; img-src 'self' data:; form-action 'self'; frame-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'"))
}

pub fn html_error(status: StatusCode, message: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    html_response(format!(
        "{PAGE_START}<p class=\"error\">{}</p>{PAGE_END}",
        escape(message)
    ))
    .with_status_code(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_page_only_offers_registration_when_enabled() {
        assert!(render_login(None, true).contains("href=\"/register\""));
        assert!(!render_login(None, false).contains("href=\"/register\""));
    }

    #[test]
    fn sign_out_form_is_inside_the_header() {
        let database = Database::in_memory().unwrap();
        let user_id = database
            .register_user("header", "correct horse battery staple")
            .unwrap();
        let page = render_home(&database, user_id, "header", &[], &[], "", None).unwrap();
        let header_end = page.find("</header>").unwrap();
        let sign_out = page.find("action=\"/logout\"").unwrap();
        assert!(sign_out < header_end);
    }
}

pub fn escape(value: &str) -> String {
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

fn tag_depth(tag: &Tag, tags: &[Tag]) -> usize {
    let mut depth = 0;
    let mut parent_id = tag.parent_id;
    while let Some(id) = parent_id {
        depth += 1;
        parent_id = tags
            .iter()
            .find(|candidate| candidate.id == id)
            .and_then(|parent| parent.parent_id);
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
