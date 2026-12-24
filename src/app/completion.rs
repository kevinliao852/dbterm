use sqlparser::{
    keywords::Keyword,
    tokenizer::{Token, Tokenizer},
};

use super::{Engine, Tab, Workspace};

const KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "JOIN", "ORDER", "GROUP", "LIMIT", "OFFSET", "HAVING", "DISTINCT",
    "LEFT", "RIGHT", "INNER", "OUTER", "CROSS", "UNION", "WITH", "DESC", "AND", "NULL", "NOT",
    "LIKE", "BETWEEN", "EXISTS", "CASE", "THEN", "ELSE", "END", "COUNT", "SUM", "AVG", "MIN",
    "MAX", "INSERT", "VALUES", "UPDATE", "DELETE", "CREATE", "TABLE", "ALTER", "DROP", "INDEX",
    "VIEW", "EXPLAIN", "BEGIN", "COMMIT", "ROLLBACK",
];

pub struct Completion {
    pub keyword: &'static str,
    pub prefix_len: usize,
}

impl Completion {
    pub fn suffix(&self) -> &'static str {
        &self.keyword[self.prefix_len..]
    }
}

fn boundary(c: char) -> bool {
    c.is_whitespace() || "(),;+-*/%=<>!".contains(c)
}

impl Workspace {
    pub fn completion(&self, engine: Engine) -> Option<Completion> {
        if self.tab != Tab::Sql {
            return None;
        }
        let (before, after) = self.sql.text().split_at(self.sql.cursor());
        let prefix = before.rsplit(boundary).next()?;
        if prefix.len() < 2 || after.starts_with(|c| !boundary(c)) {
            return None;
        }
        let keyword = KEYWORDS.iter().find(|word| {
            word.len() > prefix.len() && word[..prefix.len()].eq_ignore_ascii_case(prefix)
        })?;

        let tokens = Tokenizer::new(engine.parser_dialect(), before)
            .tokenize()
            .ok()?;
        let mut tokens = tokens.iter().rev();
        let Token::Word(word) = tokens.next()? else {
            return None;
        };
        let previous = tokens.find(|token| !matches!(token, Token::Whitespace(_)));
        if word.keyword != Keyword::NoKeyword || previous == Some(&Token::Period) {
            return None;
        }

        Some(Completion {
            keyword,
            prefix_len: prefix.len(),
        })
    }
}
