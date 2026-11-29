use super::*;

fn element_names(document: &Document, id: NodeId) -> Vec<String> {
    document
        .children(id)
        .filter_map(|child| document.node(child).as_element())
        .map(|e| e.name.local.to_string())
        .collect()
}

#[test]
fn parses_a_document_with_implied_structure() {
    let document = Document::parse_html("<p>Hello <b>world</b></p>");

    let html = document.root_element().unwrap();
    assert_eq!(element_names(&document, html), ["head", "body"]);
    let body = document.body().unwrap();
    assert_eq!(element_names(&document, body), ["p"]);
    assert_eq!(document.text_content(body), "Hello world");
    assert_eq!(document.quirks_mode, QuirksMode::Quirks);
}

#[test]
fn doctype_selects_standards_mode() {
    let document = Document::parse_html("<!DOCTYPE html><title>x</title>");
    assert_eq!(document.quirks_mode, QuirksMode::NoQuirks);
    let first = document.children(NodeId::DOCUMENT).next().unwrap();
    assert_eq!(
        document.node(first).data,
        NodeData::Doctype {
            name: "html".into()
        }
    );
}

#[test]
fn reads_attributes_and_classes() {
    let document = Document::parse_html(r#"<div id="main" class="a  b">x</div>"#);
    let body = document.body().unwrap();
    let div = document.children(body).next().unwrap();
    let element = document.node(div).as_element().unwrap();

    assert!(element.is_html("div"));
    assert_eq!(element.id(), Some("main"));
    assert_eq!(element.classes().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn recovers_from_misnested_tags() {
    // The adoption agency algorithm reparents and re-inserts nodes, which
    // exercises `insert_before`, `reparent_children` and `detach`.
    let document = Document::parse_html("<p>1<b>2<i>3</b>4</i>5</p>");
    let body = document.body().unwrap();
    assert_eq!(document.text_content(body), "12345");
    let p = document.children(body).next().unwrap();
    assert_eq!(element_names(&document, p), ["b", "i"]);
}

#[test]
fn foster_parents_text_out_of_tables() {
    let document = Document::parse_html("<table>oops<tr><td>cell</td></tr></table>");
    let body = document.body().unwrap();
    assert_eq!(element_names(&document, body), ["table"]);
    let first = document.children(body).next().unwrap();
    assert_eq!(document.node(first).as_text(), Some("oops"));
}

#[test]
fn template_contents_are_not_children() {
    let document = Document::parse_html("<template><p>inside</p></template>");
    let head = document
        .children(document.root_element().unwrap())
        .next()
        .unwrap();
    let template = document.children(head).next().unwrap();
    let element = document.node(template).as_element().unwrap();

    assert_eq!(document.children(template).count(), 0);
    let contents = element.template_contents.unwrap();
    assert_eq!(document.text_content(contents), "inside");
}

#[test]
fn descendants_stop_at_the_subtree() {
    let document = Document::parse_html("<div><p>a</p></div><p>b</p>");
    let body = document.body().unwrap();
    let div = document.children(body).next().unwrap();
    assert_eq!(document.text_content(div), "a");
    assert_eq!(document.descendants(div).count(), 3);
}

fn document_at(html: &str, url: Option<&str>) -> Document {
    let mut document = Document::parse_html(html);
    document.url = url.map(|u| Url::parse(u).unwrap());
    document
}

#[test]
fn the_base_url_is_the_documents_without_a_base_element() {
    let document = document_at("<p>hi", Some("https://example.com/a/page.html"));
    assert_eq!(document.base_url(), document.url);
    let resolve = |href| document.resolve(href).map(String::from);
    assert_eq!(
        resolve("style.css").as_deref(),
        Some("https://example.com/a/style.css")
    );
    assert_eq!(resolve("/top").as_deref(), Some("https://example.com/top"));
    assert_eq!(
        resolve("//cdn.example/x").as_deref(),
        Some("https://cdn.example/x")
    );
    assert_eq!(
        resolve("#frag").as_deref(),
        Some("https://example.com/a/page.html#frag")
    );
    assert_eq!(
        resolve("https://other.test/").as_deref(),
        Some("https://other.test/")
    );
}

#[test]
fn the_first_base_element_with_an_href_sets_the_base_url() {
    let html = "<base target=_blank><base href=../static/><base href=/ignored/><p>hi";
    let document = document_at(html, Some("https://example.com/a/b/page.html"));
    assert_eq!(
        document.base_url().map(String::from).as_deref(),
        Some("https://example.com/a/static/")
    );
    assert_eq!(
        document.resolve("img.png").map(String::from).as_deref(),
        Some("https://example.com/a/static/img.png")
    );
}

#[test]
fn file_documents_resolve_relative_to_their_folder() {
    let document = document_at("<p>hi", Some("file:///pages/test%20page.html"));
    assert_eq!(
        document.resolve("style.css").map(String::from).as_deref(),
        Some("file:///pages/style.css")
    );
}

#[test]
fn without_a_url_only_absolute_urls_resolve() {
    let document = Document::parse_html("<p>hi");
    assert_eq!(document.base_url(), None);
    assert_eq!(document.resolve("style.css"), None);
    assert_eq!(
        document
            .resolve("https://example.com/")
            .map(String::from)
            .as_deref(),
        Some("https://example.com/")
    );
    // An absolute <base href> works without a document URL; a relative one
    // can't be resolved, so there's still no base.
    let absolute = Document::parse_html("<base href=https://example.com/x/>");
    assert_eq!(
        absolute.resolve("y").map(String::from).as_deref(),
        Some("https://example.com/x/y")
    );
    assert_eq!(Document::parse_html("<base href=x/>").base_url(), None);
}

#[test]
fn an_unusable_base_href_falls_back_to_the_document_url() {
    let document = document_at("<base href='http://[bad'>", Some("https://example.com/p"));
    assert_eq!(document.base_url(), document.url);
}
