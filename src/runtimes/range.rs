//! Version requirements as npm, Composer, Python and pub write them. Anything
//! not understood is `None`, so it is never taken to be satisfied.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    /// One version, or the start of one, as `.nvmrc` holds. Several may be
    /// given, any of which will do.
    Pinned,
    /// This version or newer, as `go.mod` and `rust-version` mean it.
    Minimum,
    Npm,
    Composer,
    Python,
    Pub,
}

type Version = [u64; 3];

/// A version with as many parts as were written: `1.2` or `1.2.x` are two.
struct Partial {
    parts: Vec<u64>,
    wildcard: bool,
}

impl Partial {
    fn read(text: &str) -> Option<Self> {
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let mut parts = Vec::new();
        let mut wildcard = false;
        for (index, part) in text.split('.').enumerate() {
            if matches!(part, "*" | "x" | "X") {
                wildcard = true;
            } else if wildcard
                || index > 2
                || part.is_empty()
                || !part.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            } else {
                parts.push(part.parse().ok()?);
            }
        }
        Some(Self { parts, wildcard })
    }

    fn lower(&self) -> Version {
        let mut version = [0; 3];
        version[..self.parts.len()].copy_from_slice(&self.parts);
        version
    }

    /// The first version past everything beginning with the first `kept` parts.
    fn above(&self, kept: usize) -> Version {
        let mut version = [0; 3];
        version[..kept].copy_from_slice(&self.parts[..kept]);
        version[kept - 1] = version[kept - 1].saturating_add(1);
        version
    }
}

/// `from <= version < to`, `to` being open when absent; `outside` turns it round.
struct Span {
    from: Version,
    to: Option<Version>,
    including_to: bool,
    above_from: bool,
    outside: bool,
}

impl Span {
    fn new(from: Version, to: Option<Version>) -> Self {
        Self {
            from,
            to,
            including_to: false,
            above_from: false,
            outside: false,
        }
    }

    fn holds(&self, version: Version) -> bool {
        let above = version > self.from || (!self.above_from && version == self.from);
        let below = self
            .to
            .is_none_or(|to| version < to || (self.including_to && version == to));
        (above && below) != self.outside
    }
}

fn comparator(operator: &str, text: &str, dialect: Dialect) -> Option<Span> {
    let partial = Partial::read(text)?;
    let given = partial.parts.len();
    let any = || Span::new([0; 3], None);
    if given == 0 {
        return matches!(operator, "" | "=" | "==" | ">=").then(any);
    }
    let from = partial.lower();
    let whole = Span {
        to: Some(from),
        including_to: true,
        ..Span::new(from, None)
    };
    let prefix = Span::new(from, (given < 3).then(|| partial.above(given)));
    // npm reads `1.2` as every 1.2; Composer and Python read it as 1.2.0.
    let loose = matches!(dialect, Dialect::Npm | Dialect::Pub) && given < 3;
    let exact = || {
        if partial.wildcard || loose {
            Span::new(from, Some(partial.above(given)))
        } else {
            Span {
                to: Some(from),
                including_to: true,
                ..Span::new(from, None)
            }
        }
    };
    // `>=1.x` means what `>=1` does, but Python allows `.*` after `==` and `!=` only.
    if partial.wildcard && dialect == Dialect::Python && !matches!(operator, "==" | "!=") {
        return None;
    }
    Some(match operator {
        "" | "=" | "==" if dialect != Dialect::Python || operator == "==" => exact(),
        "!=" if matches!(dialect, Dialect::Composer | Dialect::Python) => Span {
            outside: true,
            ..exact()
        },
        ">=" => Span::new(from, None),
        ">" if loose => Span::new(prefix.to?, None),
        ">" => Span {
            above_from: true,
            ..Span::new(from, None)
        },
        "<" => Span::new([0; 3], Some(from)),
        "<=" if loose => Span::new([0; 3], prefix.to),
        "<=" => Span {
            from: [0; 3],
            ..whole
        },
        "^" if dialect != Dialect::Python => {
            let first = partial.parts.iter().position(|part| *part != 0);
            let kept = first.map_or(given, |index| index + 1);
            Span::new(from, Some(partial.above(kept)))
        }
        // `~1.2` is any 1.2 to npm, and any 1 from 1.2 to Composer.
        "~" if dialect == Dialect::Composer => {
            let kept = given.saturating_sub(1).max(1);
            Span::new(from, Some(partial.above(kept)))
        }
        "~" if dialect != Dialect::Python => Span::new(from, Some(partial.above(given.min(2)))),
        "~=" if dialect == Dialect::Python && given >= 2 => {
            Span::new(from, Some(partial.above(given - 1)))
        }
        _ => return None,
    })
}

const OPERATORS: [&str; 10] = [">=", "<=", "==", "!=", "~=", ">", "<", "=", "^", "~"];

/// Comparators that must all hold, as one alternative of a range.
fn all_of(text: &str, dialect: Dialect) -> Option<Vec<Span>> {
    let mut tokens = Vec::new();
    let mut operator = String::new();
    for token in text.split([' ', ',', '\t']).filter(|t| !t.is_empty()) {
        // `>= 18` is one comparator.
        if OPERATORS.contains(&token) {
            if !operator.is_empty() {
                return None;
            }
            operator = token.to_string();
        } else {
            tokens.push(format!("{}{token}", std::mem::take(&mut operator)));
        }
    }
    if !operator.is_empty() {
        return None;
    }
    // `1.2 - 2`.
    if tokens.len() == 3 && tokens[1] == "-" && dialect != Dialect::Python {
        let from = Partial::read(&tokens[0])?;
        let to = Partial::read(&tokens[2])?;
        let given = to.parts.len();
        if from.parts.is_empty() || given == 0 {
            return None;
        }
        let end = if given < 3 {
            Span::new([0; 3], Some(to.above(given)))
        } else {
            comparator("<=", &tokens[2], dialect)?
        };
        return Some(vec![Span::new(from.lower(), None), end]);
    }
    tokens
        .iter()
        .map(|token| {
            let operator = OPERATORS
                .iter()
                .find(|operator| token.starts_with(**operator))
                .copied()
                .unwrap_or("");
            comparator(operator, &token[operator.len()..], dialect)
        })
        .collect()
}

fn installed(text: &str) -> Option<Version> {
    let partial = Partial::read(text)?;
    (!partial.parts.is_empty() && !partial.wildcard).then(|| partial.lower())
}

/// Whether `version` meets `range`, or `None` when that cannot be told.
pub(super) fn satisfies(range: &str, dialect: Dialect, version: &str) -> Option<bool> {
    let version = installed(version)?;
    let range = range.trim();
    let alternatives: Vec<Vec<Span>> = match dialect {
        Dialect::Pinned => range
            .split_whitespace()
            .map(|one| {
                let partial = Partial::read(one)?;
                let given = partial.parts.len();
                (given > 0).then(|| {
                    let to = (given < 3).then(|| partial.above(given));
                    let mut span = Span::new(partial.lower(), to);
                    if given == 3 {
                        span.to = Some(partial.lower());
                        span.including_to = true;
                    }
                    vec![span]
                })
            })
            .collect::<Option<_>>()?,
        Dialect::Minimum => vec![vec![comparator(">=", range, dialect)?]],
        Dialect::Pub if range == "any" => return Some(true),
        _ => {
            let range = match dialect {
                // Composer once wrote "or" with one bar.
                Dialect::Composer => range.replace("||", "|").replace('|', "||"),
                _ => range.to_string(),
            };
            range
                .split("||")
                .map(|one| {
                    // An empty alternative means anything, but only to npm.
                    if one.trim().is_empty() && dialect != Dialect::Npm {
                        None
                    } else {
                        all_of(one, dialect)
                    }
                })
                .collect::<Option<_>>()?
        }
    };
    (!alternatives.is_empty()).then(|| {
        alternatives
            .iter()
            .any(|spans| spans.iter().all(|span| span.holds(version)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Dialect::*;

    #[test]
    fn ranges_are_read_as_each_tool_reads_them() {
        for (dialect, range, version, expected) in [
            (Npm, "^18.2.0", "18.9.1", true),
            (Npm, "^18.2.0", "19.0.0", false),
            (Npm, "^18.2.0", "18.1.9", false),
            (Npm, "^0.2.3", "0.2.9", true),
            (Npm, "^0.2.3", "0.3.0", false),
            (Npm, "^0.0.3", "0.0.4", false),
            (Npm, "^0.0", "0.0.9", true),
            (Npm, "^0", "0.9.0", true),
            (Npm, "~1.2.3", "1.2.9", true),
            (Npm, "~1.2.3", "1.3.0", false),
            (Npm, "~1.2", "1.3.0", false),
            (Npm, "~1", "1.9.0", true),
            (Npm, ">=18 <21", "20.11.0", true),
            (Npm, ">=18 <21", "21.0.0", false),
            (Npm, ">= 18", "18.0.0", true),
            (Npm, "^18 || ^20 || >=22", "20.1.0", true),
            (Npm, "^18 || ^20", "19.0.0", false),
            (Npm, "18.x", "18.20.0", true),
            (Npm, "18.x.x", "19.0.0", false),
            (Npm, "20", "20.5.0", true),
            (Npm, "*", "1.0.0", true),
            (Npm, "", "1.0.0", true),
            (Npm, "1.2 - 2.3", "2.3.9", true),
            (Npm, "1.2.0 - 2.3.0", "2.3.1", false),
            (Npm, ">1.2", "1.2.5", false),
            (Npm, ">1.2", "1.3.0", true),
            (Npm, "<=1.2", "1.2.9", true),
            (Npm, "v20.1.0", "20.1.0", true),
            (Composer, "^8.1", "8.4.0", true),
            (Composer, "~8.1", "8.4.0", true),
            (Composer, "~8.1.0", "8.2.0", false),
            (Composer, "8.1", "8.1.3", false),
            (Composer, "8.1.*", "8.1.3", true),
            (Composer, ">=8.1,<8.3", "8.3.0", false),
            (Composer, "^7.4|^8.0", "8.2.0", true),
            (Composer, ">8.1", "8.1.2", true),
            (Python, ">=3.9,<4", "3.12.1", true),
            (Python, ">= 3.9", "3.8.10", false),
            (Python, "~=3.9", "3.12.0", true),
            (Python, "~=3.9.2", "3.10.0", false),
            (Python, "==3.11.*", "3.11.4", true),
            (Python, "==3.11", "3.11.4", false),
            (Python, ">=3.8,!=3.9.*", "3.9.7", false),
            (Pub, ">=3.0.0 <4.0.0", "3.5.1", true),
            (Pub, "^3.4.0", "3.3.0", false),
            (Pub, "any", "1.0.0", true),
            (Pinned, "20", "20.11.0", true),
            (Pinned, "20.10.0", "20.11.0", false),
            (Pinned, "3.11.4 3.12", "3.12.2", true),
            (Minimum, "1.22", "1.21.5", false),
            (Minimum, "1.75", "1.97.0", true),
        ] {
            assert_eq!(
                satisfies(range, dialect, version),
                Some(expected),
                "{dialect:?} {range} {version}"
            );
        }
    }

    #[test]
    fn what_cannot_be_read_is_not_decided() {
        for (dialect, range) in [
            (Npm, "latest"),
            (Npm, ">=20.0.0-rc.1"),
            (Npm, "workspace:*"),
            (Npm, "^18 | ^20"),
            (Npm, ">="),
            (Npm, "1.2.3.4"),
            (Npm, "1.x.3"),
            (Composer, "dev-main"),
            (Composer, "^8.1@dev"),
            (Composer, "^8 ||"),
            (Python, "3.9"),
            (Python, "===3.9"),
            (Python, "^3.9"),
            (Pinned, "lts/iron"),
            (Pinned, "system"),
            (Pinned, ""),
            (Minimum, "1.22rc1"),
            (Npm, "99999999999999999999999"),
        ] {
            assert_eq!(satisfies(range, dialect, "20.0.0"), None, "{range}");
        }
        assert_eq!(satisfies("^1", Npm, "1.0.0-nightly"), None);
        assert_eq!(satisfies("^1", Npm, ""), None);
    }
}
