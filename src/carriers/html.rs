use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use scraper::{ElementRef, Html, Selector};

#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    pub attrs: HashMap<String, String>,
    pub rows: Vec<Vec<String>>,
    pub ancestor_ids: HashSet<String>,
    pub ancestor_classes: HashSet<String>,
}

static TABLE_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("table").expect("static CSS selector must be valid"));
static TR_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("tr").expect("static CSS selector must be valid"));
static TD_SELECTOR: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("td").expect("static CSS selector must be valid"));

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn element_text(element: &ElementRef<'_>) -> String {
    clean_text(&element.text().collect::<Vec<_>>().join(""))
}

fn is_nearest_ancestor(element: ElementRef<'_>, name: &str, expected: ElementRef<'_>) -> bool {
    element
        .ancestors()
        .filter_map(ElementRef::wrap)
        .find(|ancestor| ancestor.value().name() == name)
        .is_some_and(|ancestor| ancestor.id() == expected.id())
}

/// Extract HTML tables without mixing rows or cells from nested tables into their ancestors.
pub(crate) fn parse_tables(html: &str) -> Vec<Table> {
    let document = Html::parse_document(html);
    parse_tables_in_doc(&document)
}

pub(crate) fn parse_tables_in_doc(document: &Html) -> Vec<Table> {
    let mut tables = Vec::new();
    for table_element in document.select(&TABLE_SELECTOR) {
        let mut table = Table::default();
        for attr in table_element.value().attrs() {
            table.attrs.insert(attr.0.to_string(), attr.1.to_string());
        }
        for ancestor in table_element.ancestors().filter_map(ElementRef::wrap) {
            if let Some(id) = ancestor.value().id() {
                table.ancestor_ids.insert(id.to_string());
            }
            if let Some(classes) = ancestor.value().attr("class") {
                table
                    .ancestor_classes
                    .extend(classes.split_whitespace().map(str::to_string));
            }
        }
        for row in table_element.select(&TR_SELECTOR) {
            if !is_nearest_ancestor(row, "table", table_element) {
                continue;
            }
            let cells = row
                .select(&TD_SELECTOR)
                .filter(|cell| is_nearest_ancestor(*cell, "tr", row))
                .map(|cell| element_text(&cell))
                .collect::<Vec<_>>();
            table.rows.push(cells);
        }
        tables.push(table);
    }
    tables
}

pub(crate) fn find_table<'a>(tables: &'a [Table], id: &str) -> Option<&'a Table> {
    tables
        .iter()
        .find(|table| table.attrs.get("id").is_some_and(|value| value == id))
}

pub(crate) fn find_table_by_class<'a>(tables: &'a [Table], class_name: &str) -> Option<&'a Table> {
    tables.iter().find(|table| {
        table
            .attrs
            .get("class")
            .is_some_and(|classes| classes.split_whitespace().any(|value| value == class_name))
    })
}

pub(crate) fn tables_in_ancestor_id<'a>(tables: &'a [Table], id: &str) -> Vec<&'a Table> {
    tables
        .iter()
        .filter(|table| {
            table.ancestor_ids.contains(id)
                || table.attrs.get("id").is_some_and(|value| value == id)
        })
        .collect()
}

pub(crate) fn tables_in_ancestor_class<'a>(
    tables: &'a [Table],
    class_name: &str,
) -> Vec<&'a Table> {
    tables
        .iter()
        .filter(|table| table.ancestor_classes.contains(class_name))
        .collect()
}

pub(crate) fn element_text_by_selector(document: &Html, selector: &Selector) -> String {
    document
        .select(selector)
        .next()
        .map(|element| element_text(&element))
        .unwrap_or_default()
}

pub(crate) fn strip_tags(html: &str) -> String {
    let fragment = Html::parse_fragment(html);
    clean_text(&fragment.root_element().text().collect::<Vec<_>>().join(" "))
}

pub(crate) fn clean_status_prefix(status: &str) -> String {
    status
        .strip_prefix("접수 소포 물품 사진")
        .unwrap_or(status)
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_tables_stay_separate() {
        let html = r#"
        <html><body>
          <table id="outer">
            <tr>
              <td>outer-a</td>
              <td>
                <table id="inner">
                  <tr><td>inner-1</td><td>inner-2</td></tr>
                </table>
              </td>
            </tr>
          </table>
        </body></html>"#;
        let tables = parse_tables(html);
        let outer = find_table(&tables, "outer").unwrap();
        let inner = find_table(&tables, "inner").unwrap();
        assert_eq!(outer.rows.len(), 1);
        assert_eq!(outer.rows[0].len(), 2);
        assert_eq!(outer.rows[0][0], "outer-a");
        assert_eq!(inner.rows, vec![vec!["inner-1", "inner-2"]]);
    }
}
