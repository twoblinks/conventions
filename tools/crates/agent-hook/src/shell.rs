//! A Bash command's words, close enough to the shell's to find commands
//! and paths in it. Shell parsers on crates.io are full shells' and heavy
//! to build and start; `shlex` splits only at whitespace (`a;b` is one
//! word). Not a parser: no expansion, `$(...)` and quotes stay in a word.

/// A word or a run of operator characters (`&&`, `|`, `2>&1`'s `>&`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token {
    Word(String),
    Operator(String),
}

const OPERATOR_CHARS: &str = ";&|()<>";

/// The command without line continuations and here-documents' bodies,
/// which are text, not commands.
pub(crate) fn without_heredocs(command: &str) -> String {
    let joined = command.replace("\\\n", "");
    let mut kept = Vec::new();
    let mut ends: Vec<String> = Vec::new();
    for line in joined.split('\n') {
        if let Some(end) = ends.first() {
            if line.trim() == end {
                ends.remove(0);
            }
            continue;
        }
        kept.push(line);
        ends = heredoc_ends(line);
    }
    kept.join("\n").trim().to_owned()
}

/// The end words of the here-documents a line starts: `<<WORD`,
/// `<<-'WORD'`, `<< "WORD"`; not a here-string (`<<<`).
fn heredoc_ends(line: &str) -> Vec<String> {
    let b = line.as_bytes();
    let mut ends = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        let starts =
            &b[i..i + 2] == b"<<" && (i == 0 || b[i - 1] != b'<') && b.get(i + 2) != Some(&b'<');
        if !starts {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        if b.get(j) == Some(&b'-') {
            j += 1;
        }
        while b.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        let quote = b.get(j).copied().filter(|&c| c == b'\'' || c == b'"');
        if quote.is_some() {
            j += 1;
        }
        let start = j;
        while b
            .get(j)
            .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_')
        {
            j += 1;
        }
        let closed = quote.is_none_or(|q| b.get(j) == Some(&q));
        if j > start && closed {
            ends.push(line[start..j].to_owned());
        }
        i = j.max(i + 2);
    }
    ends
}

/// The command's tokens, quotes removed; a newline is the operator `;`.
/// `None` for an unterminated quote.
pub(crate) fn tokens(command: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\' | '$' | '`') => w.push(c),
                            c => {
                                w.push('\\');
                                w.push(c);
                            }
                        },
                        c => w.push(c),
                    }
                }
            }
            '\\' => {
                if let Some(c) = chars.next() {
                    word.get_or_insert_default().push(c);
                }
            }
            '#' if word.is_none() => while chars.next_if(|&c| c != '\n').is_some() {},
            '\n' => {
                tokens.extend(word.take().map(Token::Word));
                tokens.push(Token::Operator(";".to_owned()));
            }
            c if c.is_whitespace() => tokens.extend(word.take().map(Token::Word)),
            c if OPERATOR_CHARS.contains(c) => {
                tokens.extend(word.take().map(Token::Word));
                let mut op = c.to_string();
                while let Some(c) = chars.next_if(|&c| OPERATOR_CHARS.contains(c)) {
                    op.push(c);
                }
                tokens.push(Token::Operator(op));
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    tokens.extend(word.map(Token::Word));
    Some(tokens)
}

/// The words of each simple command, split at the operators.
pub(crate) fn simple_commands(tokens: &[Token]) -> Vec<Vec<&str>> {
    let mut commands = Vec::new();
    let mut command = Vec::new();
    for token in tokens {
        match token {
            Token::Word(w) => command.push(w.as_str()),
            Token::Operator(_) => {
                if !command.is_empty() {
                    commands.push(std::mem::take(&mut command));
                }
            }
        }
    }
    if !command.is_empty() {
        commands.push(command);
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(command: &str) -> Vec<Vec<String>> {
        let tokens = tokens(&without_heredocs(command)).unwrap();
        simple_commands(&tokens)
            .into_iter()
            .map(|c| c.into_iter().map(str::to_owned).collect())
            .collect()
    }

    #[test]
    fn splits_at_operators_and_newlines() {
        assert_eq!(
            words("cd a&&b 'c d'|e\"f g\";h\ni 2>&1"),
            [
                vec!["cd", "a"],
                vec!["b", "c d"],
                vec!["ef g"],
                vec!["h"],
                vec!["i", "2"],
                vec!["1"]
            ]
        );
    }

    #[test]
    fn quotes_and_escapes() {
        assert_eq!(words(r#"a "\"\$x\n" \ b"#), [vec!["a", r#""$x\n"#, " b"]]);
        assert_eq!(
            words("echo $(cat x) `y`"),
            [vec!["echo", "$"], vec!["cat", "x"], vec!["`y`"]]
        );
        assert_eq!(tokens("echo 'open"), None);
    }

    #[test]
    fn comments_end_at_the_line() {
        assert_eq!(words("a # b; c\nd e#f"), [vec!["a"], vec!["d", "e#f"]]);
    }

    #[test]
    fn heredoc_bodies_and_continuations() {
        assert_eq!(
            words("cat > f <<'EOF'\njj wt\nEOF\nls \\\n  -l"),
            [vec!["cat"], vec!["f"], vec!["EOF"], vec!["ls", "-l"]]
        );
        assert_eq!(
            words("a <<-A <<\"B\"\nx\n\tA\ny\nB\nc"),
            [vec!["a"], vec!["-A"], vec!["B"], vec!["c"]]
        );
        // A here-string has no body.
        assert_eq!(
            words("cat <<< x\njj wt"),
            [vec!["cat"], vec!["x"], vec!["jj", "wt"]]
        );
    }
}
