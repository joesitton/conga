//! Match configuration globs one path component at a time.
//!
//! `**` stands for any number of whole components. Hidden files match, matching is case-sensitive, and braces are
//! literal.

/// Whether a relative path, given as its components, matches a glob as a whole. An absolute glob never does.
pub fn matches(glob: &str, path: &[&str]) -> bool {
    if glob.starts_with('/') {
        return false;
    }
    let glob: Vec<&str> = glob.split('/').filter(|part| !matches!(*part, "" | ".")).collect();
    match_components(&glob, path)
}

fn match_components(glob: &[&str], path: &[&str]) -> bool {
    match (glob, path) {
        ([], _) => path.is_empty(),
        // `a/**` matches what is inside a, not a itself.
        (["**"], _) => !path.is_empty(),
        (["**", rest @ ..], _) => (0..=path.len()).any(|skipped| match_components(rest, &path[skipped..])),
        ([part, glob @ ..], [name, path @ ..]) => {
            let (part, name): (Vec<char>, Vec<char>) = (part.chars().collect(), name.chars().collect());
            match_name(&part, &name) && match_components(glob, path)
        }
        _ => false,
    }
}

fn match_name(glob: &[char], name: &[char]) -> bool {
    match (glob, name) {
        ([], _) => name.is_empty(),
        (['*', rest @ ..], _) => (0..=name.len()).any(|skipped| match_name(rest, &name[skipped..])),
        (['?', rest @ ..], [_, name @ ..]) => match_name(rest, name),
        (['[', rest @ ..], [first, name @ ..]) => match class_end(rest) {
            Some(end) => in_class(&rest[..end], *first) && match_name(&rest[end + 1..], name),
            // An unclosed bracket is literal.
            None => *first == '[' && match_name(rest, name),
        },
        ([literal, rest @ ..], [first, name @ ..]) => literal == first && match_name(rest, name),
        _ => false,
    }
}

/// Where the closing bracket is; one that comes first in the class is a member of it.
fn class_end(glob: &[char]) -> Option<usize> {
    let first = usize::from(glob.first() == Some(&'!'));
    (first + 1..glob.len()).find(|&index| glob[index] == ']')
}

fn in_class(class: &[char], character: char) -> bool {
    let (negated, mut members) = match class {
        ['!', members @ ..] => (true, members),
        _ => (false, class),
    };
    let mut found = false;
    while let [first, rest @ ..] = members {
        if let ['-', last, after @ ..] = rest {
            found |= (*first..=*last).contains(&character);
            members = after;
        } else {
            found |= *first == character;
            members = rest;
        }
    }
    found != negated
}
