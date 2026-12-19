//! The formulas of the growth planner: arithmetic over named figures, as an organization writes them itself
//! (`ceil(customers / lead_rate)`). Numbers, names, `+ - * /`, brackets and `ceil`, `floor`, `round`, `min`, `max`; nothing
//! else can be written, so a formula can do nothing but calculate.

use std::collections::HashMap;

pub const MAX_LENGTH: usize = 300;
/// Brackets in brackets; a formula somebody can read needs far fewer.
const MAX_DEPTH: usize = 20;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Sign(char),
}

/// A formula that can be read. Evaluating one twice gives the same figure twice.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f64),
    Name(String),
    Minus(Box<Expr>),
    Two(char, Box<Expr>, Box<Expr>),
    Call(&'static str, Vec<Expr>),
}

const FUNCTIONS: [&str; 5] = ["ceil", "floor", "round", "min", "max"];

/// Whether a figure may be called this: small letters, digits and _, starting with a letter, and no function's name.
pub fn is_name(s: &str) -> bool {
    (1..=40).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !FUNCTIONS.contains(&s)
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let run = |ok: fn(char) -> bool| rest.find(|c| !ok(c)).unwrap_or(rest.len());
        let taken = if c.is_whitespace() {
            c.len_utf8()
        } else if c.is_ascii_digit() || c == '.' {
            let n = run(|c| c.is_ascii_digit() || c == '.');
            let number = rest[..n]
                .parse()
                .map_err(|_| format!("\"{}\" is not a number.", &rest[..n]))?;
            out.push(Token::Number(number));
            n
        } else if c.is_ascii_alphabetic() {
            let n = run(|c| c.is_ascii_alphanumeric() || c == '_');
            out.push(Token::Name(rest[..n].to_lowercase()));
            n
        } else if "+-*/(),".contains(c) {
            out.push(Token::Sign(c));
            1
        } else {
            return Err(format!("\"{c}\" cannot be used in a formula."));
        };
        rest = &rest[taken..];
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn take(&mut self, signs: &str) -> Option<char> {
        match self.tokens.get(self.at) {
            Some(Token::Sign(c)) if signs.contains(*c) => {
                self.at += 1;
                Some(*c)
            }
            _ => None,
        }
    }

    fn close(&mut self) -> Result<(), String> {
        self.take(")")
            .map(|_| ())
            .ok_or_else(|| "A bracket is not closed.".into())
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut left = self.product()?;
        while let Some(sign) = self.take("+-") {
            left = Expr::Two(sign, Box::new(left), Box::new(self.product()?));
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut left = self.value()?;
        while let Some(sign) = self.take("*/") {
            left = Expr::Two(sign, Box::new(left), Box::new(self.value()?));
        }
        Ok(left)
    }

    /// One value; everything that nests comes through here.
    fn value(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("This formula has too many brackets in brackets.".into());
        }
        let out = self.one();
        self.depth -= 1;
        out
    }

    fn one(&mut self) -> Result<Expr, String> {
        if self.take("-").is_some() {
            return Ok(Expr::Minus(Box::new(self.value()?)));
        }
        if self.take("(").is_some() {
            let inner = self.sum()?;
            self.close()?;
            return Ok(inner);
        }
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        match token {
            Some(Token::Number(n)) => Ok(Expr::Number(n)),
            Some(Token::Name(name)) if self.take("(").is_some() => {
                let function = FUNCTIONS.into_iter().find(|f| *f == name).ok_or_else(|| {
                    format!("There is no {name}(). Use ceil, floor, round, min or max.")
                })?;
                let mut args = vec![self.sum()?];
                while self.take(",").is_some() {
                    args.push(self.sum()?);
                }
                self.close()?;
                let several = matches!(function, "min" | "max");
                if several != (args.len() > 1) {
                    let takes = if several {
                        "two or more figures"
                    } else {
                        "one figure"
                    };
                    return Err(format!("{function}() takes {takes}."));
                }
                Ok(Expr::Call(function, args))
            }
            Some(Token::Name(name)) => Ok(Expr::Name(name)),
            Some(Token::Sign(c)) => Err(format!("A figure is missing before \"{c}\".")),
            None => Err("The formula ends too early.".into()),
        }
    }
}

/// Reads a formula, or says what is wrong with it.
pub fn parse(text: &str) -> Result<Expr, String> {
    if text.trim().is_empty() {
        return Err("Write a formula.".into());
    }
    if text.len() > MAX_LENGTH {
        return Err(format!("Keep the formula under {MAX_LENGTH} characters."));
    }
    let mut p = Parser {
        tokens: tokens(text)?,
        at: 0,
        depth: 0,
    };
    let e = p.sum()?;
    match p.tokens.get(p.at) {
        None => Ok(e),
        Some(Token::Sign(')')) => Err("A bracket is closed that was never opened.".into()),
        Some(_) => Err("Put +, -, * or / between two figures.".into()),
    }
}

/// The formula with the figures' names in place of their keys, for somebody who reads it.
pub fn words(text: &str, label: impl Fn(&str) -> String) -> String {
    let Ok(all) = tokens(text) else {
        return text.to_owned();
    };
    let mut out = String::new();
    // A sign with a figure on its left is arithmetic and stands apart; any other is a minus before a figure.
    let mut after_figure = false;
    for t in all {
        match t {
            Token::Sign(c @ ('+' | '-' | '*' | '/')) if after_figure => {
                let sign = if c == '*' { '\u{d7}' } else { c };
                out.push_str(&format!(" {sign} "));
                after_figure = false;
            }
            Token::Sign(c) => {
                out.push(c);
                if c == ',' {
                    out.push(' ');
                }
                after_figure = c == ')';
            }
            Token::Number(n) => {
                out.push_str(&n.to_string());
                after_figure = true;
            }
            Token::Name(n) => {
                out.push_str(&match n.as_str() {
                    "ceil" => "round up".to_owned(),
                    "floor" => "round down".to_owned(),
                    n if FUNCTIONS.contains(&n) => n.to_owned(),
                    n => label(n),
                });
                after_figure = true;
            }
        }
    }
    out
}

impl Expr {
    /// The figures it is made of.
    pub fn names(&self) -> Vec<&str> {
        match self {
            Self::Number(_) => Vec::new(),
            Self::Name(n) => vec![n],
            Self::Minus(e) => e.names(),
            Self::Two(_, a, b) => [a.names(), b.names()].concat(),
            Self::Call(_, args) => args.iter().flat_map(Expr::names).collect(),
        }
    }

    /// Its figure; None when one of its own is not known, or it divides by zero.
    pub fn value(&self, of: &HashMap<String, Option<f64>>) -> Option<f64> {
        let v = match self {
            Self::Number(n) => *n,
            Self::Name(n) => (*of.get(n)?)?,
            Self::Minus(e) => -e.value(of)?,
            Self::Two(sign, a, b) => {
                let (a, b) = (a.value(of)?, b.value(of)?);
                match sign {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    _ if b == 0.0 => return None,
                    _ => a / b,
                }
            }
            Self::Call(f, args) => {
                let values: Vec<f64> = args.iter().map(|a| a.value(of)).collect::<Option<_>>()?;
                let first = values[0];
                match *f {
                    // 100 / 0.05 is a hair over 2000 in binary: that is 2000, not 2001.
                    "ceil" => (first - first.abs().max(1.0) * 1e-9).ceil(),
                    "floor" => (first + first.abs().max(1.0) * 1e-9).floor(),
                    "round" => first.round(),
                    "min" => values.into_iter().fold(first, f64::min),
                    _ => values.into_iter().fold(first, f64::max),
                }
            }
        };
        v.is_finite().then_some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Option<f64> {
        let of = HashMap::from([
            ("price".to_owned(), Some(400.0)),
            ("rate".to_owned(), Some(0.05)),
            ("none".to_owned(), Some(0.0)),
            ("unknown".to_owned(), None),
        ]);
        parse(text).unwrap().value(&of)
    }

    #[test]
    fn calculates_like_a_calculator() {
        assert_eq!(at("2 + 3 * 4 - 6 / 2"), Some(11.0));
        assert_eq!(at("(2 + 3) * -price"), Some(-2000.0));
        assert_eq!(at("ceil(100 / rate)"), Some(2000.0));
        assert_eq!(at("ceil(101.2) + floor(1.9) + round(1.5)"), Some(105.0));
        assert_eq!(at("min(price, 3, 9) + max(1, 2)"), Some(5.0));
        assert_eq!(at("PRICE / 2"), Some(200.0));
    }

    #[test]
    fn has_no_figure_where_there_is_none() {
        for text in ["price / none", "unknown + 1", "other", "max(1, unknown)"] {
            assert_eq!(at(text), None, "{text}");
        }
    }

    #[test]
    fn says_what_is_wrong() {
        for (text, why) in [
            ("", "Write a formula."),
            ("price $ 2", "\"$\" cannot be used in a formula."),
            ("1.2.3", "\"1.2.3\" is not a number."),
            ("price 2", "Put +, -, * or / between two figures."),
            ("(price", "A bracket is not closed."),
            ("price)", "A bracket is closed that was never opened."),
            ("price +", "The formula ends too early."),
            ("* 2", "A figure is missing before \"*\"."),
            (
                "sqrt(2)",
                "There is no sqrt(). Use ceil, floor, round, min or max.",
            ),
            ("ceil(1, 2)", "ceil() takes one figure."),
            ("min(1)", "min() takes two or more figures."),
        ] {
            assert_eq!(parse(text).unwrap_err(), why, "{text}");
        }
        assert!(parse(&"(".repeat(200)).unwrap_err().contains("too many"));
        assert!(parse(&"1+".repeat(200)).unwrap_err().contains("under 300"));
    }

    #[test]
    fn reads_in_words() {
        let say = |text: &str| words(text, str::to_uppercase);
        assert_eq!(
            say("ceil(a/b)*-c + max(1.5,d)"),
            "round up(A / B) \u{d7} -C + max(1.5, D)"
        );
        assert_eq!(say("-(a - b) / floor(c)"), "-(A - B) / round down(C)");
        assert_eq!(say("a $ b"), "a $ b");
    }

    #[test]
    fn names_what_it_is_made_of() {
        let e = parse("ceil(price / rate) + -none * 2").unwrap();
        assert_eq!(e.names(), ["price", "rate", "none"]);
        assert!(is_name("lead_rate2"));
        for bad in ["", "2x", "Price", "a-b", "ceil"] {
            assert!(!is_name(bad), "{bad}");
        }
    }
}
