//! Worksheet delimiters are UI syntax; JDBC still owns statement validation.
use crate::jdbc::SqlDialect;
use sqlparser::{
    dialect::*,
    keywords::Keyword,
    tokenizer::{Location, Token, Tokenizer},
};
use std::borrow::Cow;

pub(crate) fn without_terminator(sql: &str, selected: SqlDialect) -> Cow<'_, str> {
    // Do not add tokenizer allocation before the library's existing size guard.
    if sql.len() > 8 * 1024 * 1024 || !sql.as_bytes().contains(&b';') {
        return Cow::Borrowed(sql);
    }
    let dialect: &dyn Dialect = match selected {
        SqlDialect::PostgreSql => &PostgreSqlDialect {},
        SqlDialect::SQLite => &SQLiteDialect {},
        SqlDialect::Oracle => &OracleDialect {},
        SqlDialect::Generic => &GenericDialect {},
    };
    let Ok(tokens) = Tokenizer::new(dialect, sql).tokenize_with_location() else {
        return Cow::Borrowed(sql); // Session reports the original syntax failure.
    };
    let mut significant = tokens
        .iter()
        .filter(|t| !matches!(t.token, Token::Whitespace(_)));
    let Some(last) = significant.next_back() else {
        return Cow::Borrowed(sql);
    };
    if last.token != Token::SemiColon {
        return Cow::Borrowed(sql);
    }
    // Preserve compound/procedural text conservatively. We do not parse a second
    // AST or remove any internal delimiter; Session retains its support policy.
    let first = significant.clone().next().and_then(|t| match &t.token {
        Token::Word(w) if w.quote_style.is_none() => Some(w.keyword),
        _ => None,
    });
    let procedural = matches!(
        first,
        Some(
            Keyword::BEGIN
                | Keyword::DECLARE
                | Keyword::DO
                | Keyword::IF
                | Keyword::WHILE
                | Keyword::CASE
        )
    );
    if procedural
        || significant.any(|t| {
            matches!(t.token, Token::SemiColon)
                || (first == Some(Keyword::CREATE)
                    && matches!(&t.token,
                Token::Word(w) if w.quote_style.is_none() && matches!(w.keyword,
                    Keyword::PROCEDURE | Keyword::FUNCTION | Keyword::TRIGGER | Keyword::PACKAGE)))
        })
    {
        return Cow::Borrowed(sql);
    }
    // Token locations count Unicode scalars, not UTF-8 bytes. Preserve every
    // surrounding byte, including CRLF, trailing comments and whitespace.
    let mut location = Location { line: 1, column: 1 };
    for (offset, ch) in sql.char_indices() {
        if location == last.span.start {
            if ch != ';' {
                return Cow::Borrowed(sql);
            }
            let mut output = String::with_capacity(sql.len() - 1);
            output.push_str(&sql[..offset]);
            output.push_str(&sql[offset + 1..]);
            return Cow::Owned(output);
        }
        if ch == '\n' {
            location.line += 1;
            location.column = 1;
        } else {
            location.column += 1;
        }
    }
    Cow::Borrowed(sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jdbc::validate_statement;

    #[test]
    fn removes_only_outer_terminator_for_all_supported_dialects() {
        for dialect in [
            SqlDialect::PostgreSql,
            SqlDialect::SQLite,
            SqlDialect::Oracle,
            SqlDialect::Generic,
        ] {
            for (sql, expected) in [
                (
                    "  SELECT '한글;💾', ? FROM dual; -- tail;\r\n",
                    "  SELECT '한글;💾', ? FROM dual -- tail;\r\n",
                ),
                (
                    "SELECT\r\n ';' FROM dual ; /* ; */\t",
                    "SELECT\r\n ';' FROM dual  /* ; */\t",
                ),
                (
                    "SELECT CASE WHEN 1=1 THEN ';' END;",
                    "SELECT CASE WHEN 1=1 THEN ';' END",
                ),
                ("SELECT \"BEGIN;\" FROM t;", "SELECT \"BEGIN;\" FROM t"),
                ("SELECT 1;", "SELECT 1"),
            ] {
                assert_eq!(without_terminator(sql, dialect), expected);
                assert!(
                    validate_statement(expected, dialect).is_ok(),
                    "{dialect:?}: {expected}"
                );
            }
        }
        assert_eq!(
            without_terminator(
                "INSERT INTO t VALUES(1) ON CONFLICT DO NOTHING;",
                SqlDialect::PostgreSql
            ),
            "INSERT INTO t VALUES(1) ON CONFLICT DO NOTHING"
        );
        assert_eq!(
            without_terminator("SELECT $$a;b$$; -- end", SqlDialect::PostgreSql),
            "SELECT $$a;b$$ -- end"
        );
        assert_eq!(
            without_terminator("SELECT q'[a;b]' FROM dual;", SqlDialect::Oracle),
            "SELECT q'[a;b]' FROM dual"
        );
    }

    #[test]
    fn preserves_compounds_errors_and_statement_validation() {
        for sql in [
            "SELECT 1",
            "SELECT ';' -- ;",
            "SELECT 1 /* ; */",
            "SELECT 'unterminated;",
            "BEGIN NULL; END;",
            "DECLARE x NUMBER; BEGIN NULL; END;",
            "CREATE PROCEDURE p AS BEGIN NULL; END;",
            "CREATE FUNCTION f() RETURNS INT RETURN 1;",
            "CREATE TRIGGER t AFTER INSERT ON a BEGIN INSERT INTO b VALUES(1); END;",
            "DO $$ BEGIN NULL; END $$;",
            "SELECT 1; SELECT 2;",
            "SELECT 1;;",
        ] {
            for dialect in [
                SqlDialect::PostgreSql,
                SqlDialect::SQLite,
                SqlDialect::Oracle,
                SqlDialect::Generic,
            ] {
                let forwarded = without_terminator(sql, dialect);
                assert_eq!(forwarded, sql);
                assert_eq!(
                    validate_statement(sql, dialect).is_ok(),
                    validate_statement(&forwarded, dialect).is_ok()
                );
            }
        }
        for sql in ["COMMIT;", "CALL p();", "SELECT 1; SELECT 2;"] {
            assert!(
                validate_statement(
                    &without_terminator(sql, SqlDialect::Oracle),
                    SqlDialect::Oracle
                )
                .is_err()
            );
        }
        let oversized = format!("{};", " ".repeat(8 * 1024 * 1024));
        assert!(matches!(
            without_terminator(&oversized, SqlDialect::Oracle),
            Cow::Borrowed(_)
        ));
    }
}
