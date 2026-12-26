use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim().strip_prefix('v').unwrap_or(text.trim());
        let core = trimmed.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().unwrap_or("0").parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }

    #[must_use]
    pub fn text(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Any,
    Eq,
    Ge,
    Gt,
    Le,
    Lt,
    Caret,
    Tilde,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Constraint {
    op: Op,
    ver: Version,
}

impl Constraint {
    fn matches(&self, candidate: Version) -> bool {
        match self.op {
            Op::Any => true,
            Op::Eq => candidate == self.ver,
            Op::Ge => candidate >= self.ver,
            Op::Gt => candidate > self.ver,
            Op::Le => candidate <= self.ver,
            Op::Lt => candidate < self.ver,
            Op::Caret => {
                let upper = if self.ver.major > 0 {
                    Version {
                        major: self.ver.major + 1,
                        minor: 0,
                        patch: 0,
                    }
                } else if self.ver.minor > 0 {
                    Version {
                        major: 0,
                        minor: self.ver.minor + 1,
                        patch: 0,
                    }
                } else {
                    Version {
                        major: 0,
                        minor: 0,
                        patch: self.ver.patch + 1,
                    }
                };
                candidate >= self.ver && candidate < upper
            }
            Op::Tilde => {
                let upper = Version {
                    major: self.ver.major,
                    minor: self.ver.minor + 1,
                    patch: 0,
                };
                candidate >= self.ver && candidate < upper
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRange {
    raw: String,
    clauses: Vec<Constraint>,
}

impl Default for VersionRange {
    fn default() -> Self {
        Self {
            raw: "*".to_string(),
            clauses: vec![Constraint {
                op: Op::Any,
                ver: Version::default(),
            }],
        }
    }
}

impl VersionRange {
    pub fn parse(text: &str) -> Option<Self> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut clauses = Vec::new();
        for token in trimmed.split_whitespace() {
            if token == "*" {
                clauses.push(Constraint {
                    op: Op::Any,
                    ver: Version::default(),
                });
                continue;
            }
            let (op, rest) = if let Some(r) = token.strip_prefix(">=") {
                (Op::Ge, r)
            } else if let Some(r) = token.strip_prefix("<=") {
                (Op::Le, r)
            } else if let Some(r) = token.strip_prefix('>') {
                (Op::Gt, r)
            } else if let Some(r) = token.strip_prefix('<') {
                (Op::Lt, r)
            } else if let Some(r) = token.strip_prefix('^') {
                (Op::Caret, r)
            } else if let Some(r) = token.strip_prefix('~') {
                (Op::Tilde, r)
            } else if let Some(r) = token.strip_prefix('=') {
                (Op::Eq, r)
            } else {
                (Op::Eq, token)
            };
            let ver = Version::parse(rest)?;
            clauses.push(Constraint { op, ver });
        }
        Some(Self {
            raw: trimmed.to_string(),
            clauses,
        })
    }

    #[must_use]
    pub fn matches(&self, candidate: Version) -> bool {
        self.clauses.iter().all(|c| c.matches(candidate))
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_matches_ranges() {
        let range = VersionRange::parse(">=7.0.0 <8.0.0").unwrap();
        assert!(range.matches(Version::parse("7.3.1").unwrap()));
        assert!(!range.matches(Version::parse("6.9.9").unwrap()));
        assert!(!range.matches(Version::parse("8.0.0").unwrap()));
    }
}
