use crate::db::{Database, Link, Tag};
use tiny_http::{Header, Response, StatusCode};

const PAGE_START: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Holster</title><link rel=\"stylesheet\" href=\"/style.css\"></head><body><header><a class=\"wordmark\" href=\"/\">holster</a><span>Personal link archive</span></header><main>";
const PAGE_START_SIGNED_IN: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Holster</title><link rel=\"stylesheet\" href=\"/style.css\"><script src=\"/title-lookup.js\" defer></script><script src=\"/tag-picker.js\" defer></script><script src=\"/sidebar.js\" defer></script></head><body><header><a class=\"wordmark\" href=\"/links\">holster</a><span>Personal link archive</span><div class=\"header-account\"><span>Signed in as <strong>{username}</strong></span><form method=\"post\" action=\"/logout\"><button class=\"quiet\" type=\"submit\">Sign out</button></form></div></header>";
const PAGE_END: &str = "</main></body></html>";
pub const STYLESHEET: &str = include_str!("style.css");
pub const TITLE_LOOKUP_SCRIPT: &str = include_str!("title-lookup.js");
pub const TAG_PICKER_SCRIPT: &str = include_str!("tag-picker.js");
pub const SIDEBAR_SCRIPT: &str = include_str!("sidebar.js");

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

pub fn render_archive_preview(
    link: &Link,
    username: &str,
    quick_links: &[Link],
    tags: &[Tag],
    show_sidebar: bool,
) -> String {
    let mut page = signed_in_page_start(username, "links", quick_links, tags, show_sidebar);
    page.push_str(&format!(
        "<div class=\"preview-head\"><a href=\"/links\">&larr; All links</a><div><h1>{}</h1><a href=\"{}\" rel=\"noreferrer\">Original page</a></div></div><iframe class=\"snapshot\" title=\"Archived page\" sandbox=\"allow-scripts\" src=\"/archive/{}/content\"></iframe>",
        escape(&link.title),
        escape(&link.url),
        link.id
    ));
    signed_in_page_end(page)
}

pub fn render_links_page(
    database: &Database,
    owner_id: i64,
    username: &str,
    links: &[Link],
    quick_links: &[Link],
    tags: &[Tag],
    search: &str,
    selected_tag: Option<i64>,
    show_sidebar: bool,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut page = signed_in_page_start(username, "links", quick_links, tags, show_sidebar);
    page.push_str("<section class=\"toolbar\"><form class=\"search\" method=\"get\" action=\"/links\"><input name=\"q\" type=\"search\" placeholder=\"Search titles\" value=\"");
    page.push_str(&escape(search));
    page.push_str("\"><select name=\"tag\"><option value=\"\">All tags</option>");
    for tag in tags {
        let selected = if Some(tag.id) == selected_tag {
            " selected"
        } else {
            ""
        };
        page.push_str(&format!(
            "<option value=\"{}\"{}>{}</option>",
            tag.id,
            selected,
            escape(&tag_path(tag, tags))
        ));
    }
    page.push_str("</select><button type=\"submit\">Search</button></form></section>");
    render_link_results(&mut page, database, owner_id, links, tags)?;
    Ok(signed_in_page_end(page))
}

pub fn render_new_link_page(
    username: &str,
    quick_links: &[Link],
    tags: &[Tag],
    show_sidebar: bool,
) -> String {
    let mut page = signed_in_page_start(username, "new", quick_links, tags, show_sidebar);
    page.push_str("<section class=\"add-link\"><h1>Save a link</h1><form id=\"add-link-form\" method=\"post\" action=\"/links\"><div class=\"fields\"><input id=\"link-url\" name=\"url\" type=\"url\" required placeholder=\"https://example.com/article\"><input id=\"link-title\" name=\"title\" placeholder=\"Title (optional)\"><button type=\"submit\">Add link</button></div><div class=\"tag-entry\"><div class=\"tag-input\"><label for=\"tag-input\">Tags</label><div class=\"tag-field\"><input id=\"tag-input\" list=\"available-tags\" autocomplete=\"off\" placeholder=\"Choose or enter a tag\"><button id=\"add-tag\" type=\"button\">Add tag</button></div><datalist id=\"available-tags\">");
    for tag in tags {
        page.push_str(&format!(
            "<option value=\"{}\" data-tag-id=\"{}\"></option>",
            escape(&tag.name),
            tag.id
        ));
    }
    page.push_str("</datalist></div><div id=\"tag-parent-field\" class=\"tag-input\" hidden><label for=\"tag-parent-input\">Parent for new tags</label><input id=\"tag-parent-input\" list=\"available-tags\" autocomplete=\"off\" placeholder=\"Optional parent tag\"></div></div><div id=\"selected-tags\" class=\"selected-tags\" aria-live=\"polite\"></div><p id=\"tag-picker-status\" class=\"title-lookup-status\" aria-live=\"polite\"></p><p class=\"title-lookup-help\">Choose a suggestion with the down arrow, or enter a new tag. New tags are saved with this link.</p><p class=\"title-lookup-help\">Leave the title blank to try automatic lookup. The site must allow browser access.</p><p id=\"title-lookup-status\" class=\"title-lookup-status\" aria-live=\"polite\"></p><label class=\"archive-toggle\"><input type=\"checkbox\" name=\"archive\"> Capture an offline snapshot</label></form></section>");
    signed_in_page_end(page)
}

pub fn render_link_error_page(
    username: &str,
    quick_links: &[Link],
    tags: &[Tag],
    show_sidebar: bool,
    message: &str,
) -> String {
    let mut page = signed_in_page_start(username, "new", quick_links, tags, show_sidebar);
    page.push_str("<section class=\"form-error\"><h1>Link not saved</h1><p class=\"error\">");
    page.push_str(&escape(message));
    page.push_str("</p><nav class=\"form-error-actions\" aria-label=\"Next steps\"><a href=\"/new\">Try another link</a><a href=\"/links\">View saved links</a></nav></section>");
    signed_in_page_end(page)
}

pub fn render_tags_page(
    username: &str,
    quick_links: &[Link],
    tags: &[Tag],
    show_sidebar: bool,
) -> String {
    let mut page = signed_in_page_start(username, "tags", quick_links, tags, show_sidebar);
    page.push_str("<section class=\"tag-create\"><h1>Manage tags</h1><form method=\"post\" action=\"/tags\"><input name=\"name\" required placeholder=\"New tag\"><select name=\"parent_id\"><option value=\"\">No parent</option>");
    for tag in tags {
        page.push_str(&format!(
            "<option value=\"{}\">{}</option>",
            tag.id,
            escape(&tag_path(tag, tags))
        ));
    }
    page.push_str("</select><button type=\"submit\">Create tag</button></form></section><section class=\"tag-list\"><h2>Your tags</h2>");
    if tags.is_empty() {
        page.push_str("<p class=\"empty\">No tags yet.</p>");
    } else {
        render_tag_tree(&mut page, tags);
    }
    page.push_str("</section>");
    signed_in_page_end(page)
}

fn render_tag_tree(page: &mut String, tags: &[Tag]) {
    let mut rendered = Vec::new();
    page.push_str("<ul class=\"tag-tree\">");
    for tag in tags.iter().filter(|tag| {
        tag.parent_id.map_or(true, |parent_id| {
            !tags.iter().any(|candidate| candidate.id == parent_id)
        })
    }) {
        render_tag_branch(page, tag, tags, &mut rendered);
    }
    for tag in tags {
        if !rendered.contains(&tag.id) {
            render_tag_branch(page, tag, tags, &mut rendered);
        }
    }
    page.push_str("</ul>");
}

fn render_tag_branch(page: &mut String, tag: &Tag, tags: &[Tag], rendered: &mut Vec<i64>) {
    if rendered.contains(&tag.id) {
        return;
    }
    rendered.push(tag.id);
    let children = tags
        .iter()
        .filter(|candidate| {
            candidate.parent_id == Some(tag.id) && !rendered.contains(&candidate.id)
        })
        .collect::<Vec<_>>();
    let class = if tag.parent_id.is_none() {
        " class=\"tag-root\""
    } else {
        ""
    };
    page.push_str(&format!(
        "<li{class}><a href=\"/links?tag={}\">{}</a>",
        tag.id,
        escape(&tag.name)
    ));
    if !children.is_empty() {
        page.push_str("<ul>");
        for child in children {
            render_tag_branch(page, child, tags, rendered);
        }
        page.push_str("</ul>");
    }
    page.push_str("</li>");
}

fn signed_in_page_start(
    username: &str,
    active_tab: &str,
    quick_links: &[Link],
    tags: &[Tag],
    show_sidebar: bool,
) -> String {
    let mut page = PAGE_START_SIGNED_IN.replace("{username}", &escape(username));
    page.push_str("<nav class=\"top-tabs\" aria-label=\"Main navigation\">");
    for (name, href, tab) in [
        ("New link", "/new", "new"),
        ("All links", "/links", "links"),
        ("Manage tags", "/tags", "tags"),
    ] {
        let active = if active_tab == tab {
            " class=\"active\" aria-current=\"page\""
        } else {
            ""
        };
        page.push_str(&format!("<a{active} href=\"{href}\">{name}</a>"));
    }
    let layout_class = if show_sidebar {
        "app-layout"
    } else {
        "app-layout no-sidebar"
    };
    page.push_str(&format!("</nav><main><div class=\"{layout_class}\">"));
    if show_sidebar {
        page.push_str("<details class=\"sidebar\"><summary class=\"sidebar-toggle\" aria-label=\"Toggle quick access menu\"><span class=\"hamburger\" aria-hidden=\"true\"></span><span class=\"sidebar-label\">Quick access</span></summary><div class=\"sidebar-content\"><details><summary>Saved links</summary><nav class=\"quick-list\" aria-label=\"Saved links\">");
        if quick_links.is_empty() {
            page.push_str("<span class=\"empty\">No saved links.</span>");
        } else {
            for link in quick_links.iter().take(12) {
                page.push_str(&format!(
                    "<a href=\"/archive/{}\" title=\"{}\">{}</a>",
                    link.id,
                    escape(&link.title),
                    escape(&link.title)
                ));
            }
        }
        page.push_str("</nav></details><details><summary>Tags</summary><nav class=\"quick-list\" aria-label=\"Tags\">");
        if tags.is_empty() {
            page.push_str("<span class=\"empty\">No tags.</span>");
        } else {
            for tag in tags {
                page.push_str(&format!(
                    "<a href=\"/links?tag={}\">{}</a>",
                    tag.id,
                    escape(&tag_path(tag, tags))
                ));
            }
        }
        page.push_str("</nav></details></div></details>");
    }
    page.push_str("<section class=\"page-content\">");
    page
}

fn signed_in_page_end(mut page: String) -> String {
    page.push_str("</section></div></main></body></html>");
    page
}

fn render_link_results(
    page: &mut String,
    database: &Database,
    owner_id: i64,
    links: &[Link],
    tags: &[Tag],
) -> Result<(), Box<dyn std::error::Error>> {
    page.push_str(&format!("<section class=\"results\"><div class=\"results-head\"><h1>All links</h1><span>{} links</span></div>", links.len()));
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
    Ok(())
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
        let page =
            render_links_page(&database, 1, "header", &[], &[], &[], "", None, true).unwrap();
        let header_end = page.find("</header>").unwrap();
        let sign_out = page.find("action=\"/logout\"").unwrap();
        assert!(sign_out < header_end);
    }

    #[test]
    fn signed_in_pages_have_tabs_sidebar_and_separate_content() {
        let database = Database::in_memory().unwrap();
        let links =
            render_links_page(&database, 1, "header", &[], &[], &[], "", None, true).unwrap();
        let new_link = render_new_link_page("header", &[], &[], true);
        let tags = render_tags_page("header", &[], &[], true);

        for page in [&links, &new_link, &tags] {
            assert!(page.contains("class=\"top-tabs\""));
            assert!(page.contains("<script src=\"/sidebar.js\" defer></script>"));
            assert!(page.contains("<details class=\"sidebar\"><summary class=\"sidebar-toggle\" aria-label=\"Toggle quick access menu\">"));
            assert!(page.contains("Quick access"));
        }
        assert!(links.contains("<h1>All links</h1>"));
        assert!(!links.contains("id=\"add-link-form\""));
        assert!(new_link.contains("id=\"add-link-form\""));
        assert!(!new_link.contains("<h1>All links</h1>"));
        assert!(tags.contains("<h1>Manage tags</h1>"));
        assert!(!tags.contains("id=\"add-link-form\""));
    }

    #[test]
    fn new_link_page_has_tag_and_parent_suggestions() {
        let tags = vec![
            Tag {
                id: 7,
                name: "Engineering".to_owned(),
                parent_id: None,
            },
            Tag {
                id: 8,
                name: "Reading".to_owned(),
                parent_id: Some(7),
            },
        ];
        let page = render_new_link_page("header", &[], &tags, true);

        assert!(page.contains("id=\"tag-input\" list=\"available-tags\""));
        assert!(page.contains("id=\"tag-parent-field\" class=\"tag-input\" hidden"));
        assert!(page.contains("id=\"tag-parent-input\" list=\"available-tags\""));
        assert!(page.contains("<option value=\"Engineering\" data-tag-id=\"7\"></option>"));
        assert!(page.contains("<option value=\"Reading\" data-tag-id=\"8\"></option>"));
        assert!(!page.contains("<option value=\"Engineering / Reading\""));
    }

    #[test]
    fn manage_tags_renders_nested_clickable_filters() {
        let tags = vec![
            Tag {
                id: 2,
                name: "Reading".to_owned(),
                parent_id: Some(1),
            },
            Tag {
                id: 1,
                name: "Work".to_owned(),
                parent_id: None,
            },
        ];
        let page = render_tags_page("header", &[], &tags, true);

        assert!(page.contains(
            "<ul class=\"tag-tree\"><li class=\"tag-root\"><a href=\"/links?tag=1\">Work</a><ul><li><a href=\"/links?tag=2\">Reading</a></li></ul></li></ul>"
        ));
    }

    #[test]
    fn signed_in_pages_can_hide_sidebar() {
        let page = render_tags_page("header", &[], &[], false);

        assert!(page.contains("class=\"app-layout no-sidebar\""));
        assert!(!page.contains("class=\"sidebar\""));
    }

    #[test]
    fn link_error_page_has_actions_to_continue() {
        let page = render_link_error_page("header", &[], &[], true, "This URL is already saved.");

        assert!(page.contains("<h1>Link not saved</h1>"));
        assert!(page.contains("href=\"/new\">Try another link</a>"));
        assert!(page.contains("href=\"/links\">View saved links</a>"));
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
