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
