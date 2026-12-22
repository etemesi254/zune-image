/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Splits a drawing string into words, numbers and quoted strings.

use super::super::render::Res;
use super::super::shape::{number_length, Point};
use crate::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub text: String,
    /// It was in quotes or braces, so it is not a keyword
    pub quoted: bool,
}

#[derive(Copy, Clone)]
pub struct Tokens<'a> {
    source: &'a str,
    /// Bytes read so far
    at: usize,
    /// It is one argument, whatever is in it
    whole: bool,
}

impl<'a> Tokens<'a> {
    pub fn new(source: &'a str) -> Tokens<'a> {
        Tokens { source, at: 0, whole: false }
    }

    /// `source` is a single argument, for example a name with spaces
    pub fn single(source: &'a str) -> Tokens<'a> {
        Tokens { source, at: 0, whole: true }
    }

    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }

    fn skip_space(&mut self) {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
    }

    /// Skip separators between keywords, and `#` comments
    pub fn skip_filler(&mut self) {
        loop {
            self.skip_space();
            match self.rest().bytes().next() {
                Some(b';' | b',') => self.at += 1,
                Some(b'#') => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
                _ => return,
            }
        }
    }

    pub fn next(&mut self) -> Option<Token> {
        if self.whole {
            let text = self.rest().to_string();
            self.at = self.source.len();
            return (!text.is_empty()).then_some(Token { text, quoted: false });
        }
        self.skip_space();
        let rest = self.rest();
        let first = rest.chars().next()?;
        let close = match first {
            '"' | '\'' | '`' => Some(first),
            '{' => Some('}'),
            _ => None,
        };
        if let Some(close) = close {
            let mut text = String::new();
            let mut chars = rest.char_indices().skip(1).peekable();
            let mut depth = 0;
            while let Some((i, c)) = chars.next() {
                let escaped = chars.peek().map(|&(_, next)| next);
                if c == '\\' && escaped.is_some_and(|e| e == close || e == '\\') {
                    text.extend(escaped);
                    chars.next();
                } else if c == close && depth == 0 {
                    self.at += i + c.len_utf8();
                    return Some(Token { text, quoted: true });
                } else {
                    if close == '}' {
                        depth += i32::from(c == '{') - i32::from(c == '}');
                    }
                    text.push(c);
                }
            }
            // no closing quote: the rest of the string
            self.at = self.source.len();
            return Some(Token { text, quoted: true });
        }
        let len = if let Some(len) = number_length(rest) {
            len + usize::from(rest[len..].starts_with('%'))
        } else if first.is_alphabetic() || matches!(first, '#' | '/' | '.' | '@' | '~' | '_') {
            // a color such as rgb(1, 2, 3) is one word
            let mut depth = 0;
            rest.find(|c: char| {
                depth += i32::from(c == '(') - i32::from(c == ')');
                depth <= 0 && (c.is_whitespace() || matches!(c, ',' | ';' | '='))
            })
            .unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        self.at += len;
        Some(Token { text: rest[..len].to_string(), quoted: false })
    }

    pub fn peek(&self) -> Option<Token> {
        self.clone_next().0
    }

    fn clone_next(&self) -> (Option<Token>, Tokens<'a>) {
        let mut copy = *self;
        (copy.next(), copy)
    }

    /// The next token as an argument, without the comma before it
    pub fn argument(&mut self, what: &str) -> Res<String> {
        self.skip_comma();
        self.next().map(|t| t.text).ok_or_else(|| format!("missing {what}").into())
    }

    fn skip_comma(&mut self) {
        if self.whole {
            return;
        }
        self.skip_space();
        if self.rest().starts_with(',') {
            self.at += 1;
        }
    }

    pub fn at_number(&self) -> bool {
        let rest = self.rest().trim_start();
        let rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
        number_length(rest).is_some()
    }

    pub fn number(&mut self) -> Res<f64> {
        let word = self.argument("a number")?;
        // a % sign after coordinates means nothing
        word.trim_end_matches('%')
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("expected a number, got `{word}`").into())
    }

    /// A number from 0 to 1, or a percentage
    pub fn fraction(&mut self) -> Res<f64> {
        let mut copy = *self;
        let percent = copy.argument("a number")?.ends_with('%');
        Ok(self.number()? * if percent { 0.01 } else { 1.0 })
    }

    pub fn point(&mut self) -> Res<Point> {
        Ok((self.number()?, self.number()?))
    }

    /// As many points as there are
    pub fn points(&mut self) -> Res<Vec<Point>> {
        let mut points = vec![];
        while self.at_number() {
            points.push(self.point()?);
        }
        Ok(points)
    }

    /// Everything up to the `pop` for the `push` that was just read. That `pop` and what it
    /// pops are skipped.
    pub fn block(&mut self) -> Res<&'a str> {
        let start = self.at;
        let mut depth = 1;
        loop {
            self.skip_space();
            let end = self.at;
            let token = self.next().ok_or("`push` without a matching `pop`")?;
            if token.quoted {
                continue;
            }
            if token.text.eq_ignore_ascii_case("push") {
                depth += 1;
            } else if token.text.eq_ignore_ascii_case("pop") {
                depth -= 1;
                if depth == 0 {
                    self.next();
                    return Ok(&self.source[start..end]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        let mut tokens = Tokens::new(source);
        std::iter::from_fn(|| tokens.next()).map(|t| t.text).collect()
    }

    #[test]
    fn splits() {
        assert_eq!(all("line 0,0 10-5"), ["line", "0", ",", "0", "10", "-5"]);
        assert_eq!(all("fill rgb(1, 2, 3) x"), ["fill", "rgb(1, 2, 3)", "x"]);
        assert_eq!(all(r#"text 1,2 'it\'s' "a b" {c {d} e}"#)[4..], ["it's", "a b", "c {d} e"]);
        assert_eq!(
            all("fill-opacity 50% #ff0 image.png"),
            ["fill-opacity", "50%", "#ff0", "image.png"]
        );
        assert_eq!(all("'open é"), ["open é"]);
        assert_eq!(all("é ¬ x"), ["é", "¬", "x"]);
    }

    #[test]
    fn blocks_nest() {
        let mut tokens = Tokens::new("push defs a push b c pop b 'pop' pop defs rest");
        tokens.next();
        tokens.next();
        assert_eq!(tokens.block().unwrap().trim(), "a push b c pop b 'pop'");
        assert_eq!(tokens.next().unwrap().text, "rest");
        assert!(Tokens::new("a b").block().is_err());
    }

    #[test]
    fn numbers_and_points() {
        let mut tokens = Tokens::new("1,2 3 4,5 6 end");
        assert_eq!(tokens.points().unwrap(), [(1.0, 2.0), (3.0, 4.0), (5.0, 6.0)]);
        assert!(tokens.number().is_err());
        assert_eq!(Tokens::new("25%").fraction().unwrap(), 0.25);
        assert!(Tokens::new("1 x").point().is_err());
        assert!(Tokens::new("1e999").number().is_err());
    }
}
