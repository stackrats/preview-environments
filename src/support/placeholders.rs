use std::collections::BTreeMap;

pub fn expand(pattern: &str, values: &BTreeMap<String, String>) -> String {
    let mut expanded = String::with_capacity(pattern.len());
    let mut rest = pattern;

    while let Some((before, name, after)) = next(rest) {
        expanded.push_str(before);

        match values.get(name) {
            Some(value) => expanded.push_str(value),
            None => {
                expanded.push('{');
                expanded.push_str(name);
                expanded.push('}');
            }
        }

        rest = after;
    }

    expanded.push_str(rest);
    expanded
}

pub fn unknown<'a>(pattern: &'a str, site_keys: &[String]) -> Vec<&'a str> {
    let mut unknown = Vec::new();
    let mut rest = pattern;

    while let Some((_, name, after)) = next(rest) {
        if !is_known(name, site_keys) {
            unknown.push(name);
        }

        rest = after;
    }

    unknown
}

fn is_known(name: &str, site_keys: &[String]) -> bool {
    if name == "name" || name == "site" || name == "server.domain" {
        return true;
    }

    let mut parts = name.split('.');

    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some("sites"), Some(key), Some("url" | "domain"), None) if site_keys.iter().any(|known| known == key)
    )
}

fn next(text: &str) -> Option<(&str, &str, &str)> {
    let mut offset = 0;

    while let Some(start) = text[offset..].find('{').map(|index| index + offset) {
        let length = text[start..].find('}')?;
        let name = &text[start + 1..start + length];

        if is_placeholder(name) {
            return Some((&text[..start], name, &text[start + length + 1..]));
        }

        offset = start + 1;
    }

    None
}

fn is_placeholder(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|part| {
            part.starts_with(|first: char| first.is_ascii_lowercase())
                && part
                    .chars()
                    .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_')
        })
}
