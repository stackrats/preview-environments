pub fn get(contents: &str, key: &str) -> Option<String> {
    contents.lines().rev().find_map(|line| {
        let (name, value) = parse_line(line)?;

        (name == key).then(|| unquote(value))
    })
}

pub fn set(contents: &str, key: &str, value: &str) -> String {
    let line = format!("{key}={}", quote(value));
    let mut replaced = false;

    let mut lines: Vec<String> = contents
        .lines()
        .filter_map(|existing| match parse_line(existing) {
            Some((name, _)) if name == key && replaced => None,
            Some((name, _)) if name == key => {
                replaced = true;

                Some(line.clone())
            }
            _ => Some(existing.to_owned()),
        })
        .collect();

    if !replaced {
        lines.push(line);
    }

    let mut updated = lines.join("\n");
    updated.push('\n');
    updated
}

pub fn has(contents: &str, key: &str) -> bool {
    contents
        .lines()
        .any(|line| parse_line(line).is_some_and(|(name, _)| name == key))
}

pub fn replace_host(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() || from == to {
        return text.to_owned();
    }

    let mut replaced = String::with_capacity(text.len());
    let mut rest = text;

    while let Some(index) = rest.find(from) {
        let before = rest[..index].chars().next_back();
        let mut after = rest[index + from.len()..].chars();
        let continues = match after.next() {
            Some('.') => after.next().is_some_and(is_host_character),
            next => next.is_some_and(is_host_character),
        };
        let is_whole = !before.is_some_and(|character| is_host_character(character) || character == '.') && !continues;

        replaced.push_str(&rest[..index]);
        replaced.push_str(if is_whole { to } else { from });
        rest = &rest[index + from.len()..];
    }

    replaced.push_str(rest);
    replaced
}

fn is_host_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_' || character == '-'
}

fn parse_line(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line);

    if line.starts_with('#') {
        return None;
    }

    let (name, value) = line.split_once('=')?;
    let name = name.trim();

    let is_name = !name.is_empty()
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '.');

    is_name.then_some((name, value))
}

fn unquote(value: &str) -> String {
    let value = value.trim();

    for quote in ['"', '\''] {
        if let Some(inner) = value.strip_prefix(quote).and_then(|value| value.strip_suffix(quote)) {
            return if quote == '"' {
                inner.replace("\\\"", "\"").replace("\\\\", "\\")
            } else {
                inner.to_owned()
            };
        }
    }

    value.split(" #").next().unwrap_or_default().trim().to_owned()
}

fn quote(value: &str) -> String {
    let is_plain = value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "_-./:@,+=".contains(character));

    if is_plain {
        value.to_owned()
    } else if !value.contains('\'') {
        format!("'{value}'")
    } else {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
}
