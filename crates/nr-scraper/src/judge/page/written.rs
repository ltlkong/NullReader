//! An XPath expression as a rule writes it, read before any package compiles it.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A string literal's text.
    Literal(String),
    /// A `$name`.
    Variable(String),
    Name(String),
    Open,
    Close,
    Comma,
    /// Anything else, one character.
    Other(char),
}

struct Lexed {
    token: Token,
    start: usize,
    end: usize,
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_name_part(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn lex(source: &str) -> Result<Vec<Lexed>, String> {
    let mut out = Vec::new();
    let mut chars = source.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let name = |chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>, from: usize| {
            let mut end = from;
            while let Some((at, c)) = chars.peek().copied() {
                if !is_name_part(c) {
                    break;
                }
                end = at + c.len_utf8();
                chars.next();
            }
            // A name ends in no `-` or `.`: `$a -1`, `a.`
            let text = source[from..end].trim_end_matches(['-', '.']);
            (text.to_string(), from + text.len())
        };
        let token = match c {
            c if c.is_whitespace() => continue,
            '"' | '\'' => {
                let Some(len) = source[start + 1..].find(c) else {
                    return Err(format!("a string is left open at {start}"));
                };
                let end = start + 1 + len;
                while chars.peek().is_some_and(|(at, _)| *at <= end) {
                    chars.next();
                }
                out.push(Lexed {
                    token: Token::Literal(source[start + 1..end].to_string()),
                    start,
                    end: end + 1,
                });
                continue;
            }
            '$' => {
                let (text, end) = name(&mut chars, start + 1);
                if text.is_empty() {
                    return Err(format!("`$` names no variable at {start}"));
                }
                out.push(Lexed {
                    token: Token::Variable(text),
                    start,
                    end,
                });
                continue;
            }
            c if is_name_start(c) => {
                let (text, end) = name(&mut chars, start);
                out.push(Lexed {
                    token: Token::Name(text),
                    start,
                    end,
                });
                continue;
            }
            '(' => Token::Open,
            ')' => Token::Close,
            ',' => Token::Comma,
            other => Token::Other(other),
        };
        out.push(Lexed {
            token,
            start,
            end: start + c.len_utf8(),
        });
    }
    Ok(out)
}

/// The text of `source` when it is one string and nothing else (a pattern a named condition
/// writes).
pub(super) fn literal(source: &str) -> Result<Option<String>, String> {
    Ok(match lex(source)?.as_slice() {
        [
            Lexed {
                token: Token::Literal(text),
                ..
            },
        ] => Some(text.clone()),
        _ => None,
    })
}

/// The named conditions of a seed set (`conditions.yaml`), each an XPath expression read as
/// `$<id>`.
pub(crate) type Conditions = HashMap<String, String>;

/// `source` with every named condition it reads put in its place (those they read too), each in
/// brackets.
pub(super) fn expand(source: &str, conditions: &Conditions) -> Result<String, String> {
    fn go(
        source: &str,
        conditions: &Conditions,
        within: &mut Vec<String>,
    ) -> Result<String, String> {
        let mut out = String::with_capacity(source.len());
        let mut at = 0;
        for lexed in lex(source)? {
            let Token::Variable(name) = &lexed.token else {
                continue;
            };
            let Some(condition) = conditions.get(name) else {
                continue;
            };
            if within.contains(name) {
                return Err(format!("condition `{name}` reads itself"));
            }
            within.push(name.clone());
            let expanded = go(condition, conditions, within)
                .map_err(|e| format!("condition `{name}`: {e}"))?;
            within.pop();
            out.push_str(&source[at..lexed.start]);
            out.push('(');
            out.push_str(expanded.trim());
            out.push(')');
            at = lexed.end;
        }
        out.push_str(&source[at..]);
        Ok(out)
    }
    go(source, conditions, &mut Vec::new())
}

/// A call of a function as written.
#[derive(Debug, PartialEq)]
pub(super) struct Call {
    pub name: String,
    pub arguments: Vec<Option<String>>,
}

/// What an expression names.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Named {
    /// The `$variables`, each once.
    pub variables: Vec<String>,
    pub calls: Vec<Call>,
}

/// XPath's node tests written like calls.
const NODE_TESTS: [&str; 4] = ["node", "text", "comment", "processing-instruction"];
const OPERATORS: [&str; 4] = ["and", "or", "div", "mod"];

/// The variables and the function calls of `source` (named conditions already in their places).
pub(super) fn named(source: &str) -> Result<Named, String> {
    // The calls open at each depth, and the tokens of their argument now.
    struct OpenCall {
        call: Option<Call>,
        argument: Vec<Token>,
    }

    let tokens = lex(source)?;
    let mut found = Named::default();
    let mut open: Vec<OpenCall> = Vec::new();
    let written = |argument: &[Token]| -> Option<String> {
        let inner: Vec<&Token> = argument
            .iter()
            .filter(|t| !matches!(t, Token::Open | Token::Close))
            .collect();
        match inner.as_slice() {
            [Token::Literal(text)] => Some(text.clone()),
            _ => None,
        }
    };
    let mut after_operand = false;
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i].token;
        i += 1;
        if let Some(top) = open.last_mut() {
            match token {
                Token::Comma if top.call.is_some() => {
                    let argument = std::mem::take(&mut top.argument);
                    if let Some(call) = &mut top.call {
                        call.arguments.push(written(&argument));
                    }
                }
                Token::Close | Token::Open => {}
                other => top.argument.push(other.clone()),
            }
        }
        match token {
            Token::Variable(name) => {
                if !found.variables.contains(name) {
                    found.variables.push(name.clone());
                }
                after_operand = true;
            }
            Token::Name(name) => {
                let operator = after_operand && OPERATORS.contains(&name.as_str());
                let calls = matches!(tokens.get(i).map(|t| &t.token), Some(Token::Open));
                if calls && !operator && !NODE_TESTS.contains(&name.as_str()) {
                    open.push(OpenCall {
                        call: Some(Call {
                            name: name.clone(),
                            arguments: Vec::new(),
                        }),
                        argument: Vec::new(),
                    });
                    // Its bracket is taken with it.
                    i += 1;
                    after_operand = false;
                } else {
                    after_operand = !operator;
                }
            }
            Token::Open => {
                open.push(OpenCall {
                    call: None,
                    argument: Vec::new(),
                });
                after_operand = false;
            }
            Token::Close => {
                let Some(closed) = open.pop() else {
                    return Err("a bracket closes none".into());
                };
                if let Some(mut call) = closed.call {
                    if !closed.argument.is_empty() || !call.arguments.is_empty() {
                        call.arguments.push(written(&closed.argument));
                    }
                    found.calls.push(call);
                } else if let Some(top) = open.last_mut() {
                    // A bracketed part of an argument stays part of it.
                    top.argument.push(Token::Open);
                    top.argument.extend(closed.argument);
                    top.argument.push(Token::Close);
                }
                after_operand = true;
            }
            Token::Literal(_) => after_operand = true,
            Token::Comma => after_operand = false,
            Token::Other(c) => after_operand = matches!(c, ']' | '.' | '*') || c.is_ascii_digit(),
        }
    }
    if !open.is_empty() {
        return Err("a bracket is left open".into());
    }
    Ok(found)
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/page/written.rs"]
mod tests;
