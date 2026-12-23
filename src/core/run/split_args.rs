/// Splits a command line fragment such as `-Dname="a b" -Xss2m` into arguments.
///
/// - Whitespace separates arguments.
/// - Single quotes keep everything up to the next `'` as written.
/// - Double quotes keep whitespace and single quotes; `\"` is a literal `"`.
/// - Outside quotes, `\'` and `\"` are a literal quote.
/// - Any other backslash is literal, also before whitespace, so `C:\foo`, `C:\dir\`
///   and `\\server\share` are unchanged. Directly before a quote it can escape,
///   `\\` stands for one backslash.
/// - `""` and `''` produce an empty argument.
///
/// Without quote characters the result is the same as splitting on whitespace.
/// No variables, globs or `~` are expanded. An unclosed quote is an error.
pub fn split_args(input: &str) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    // `None` between arguments, so that `""` can still produce an empty one
    let mut current: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();

    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some('\''), c) => current.get_or_insert_default().push(c),
            (_, '\\') => {
                let mut count = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    count += 1;
                }
                let escapable = chars
                    .peek()
                    .is_some_and(|&next| next == '"' || (quote.is_none() && next == '\''));
                let word = current.get_or_insert_default();
                if escapable {
                    word.extend(std::iter::repeat_n('\\', count / 2));
                    if count % 2 == 1 {
                        word.extend(chars.next());
                    }
                } else {
                    word.extend(std::iter::repeat_n('\\', count));
                }
            }
            (None, '\'' | '"') => {
                quote = Some(c);
                current.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => args.extend(current.take()),
            (_, c) => current.get_or_insert_default().push(c),
        }
    }

    match quote {
        Some('\'') => Err("unterminated single quote".to_string()),
        Some(_) => Err("unterminated double quote".to_string()),
        None => {
            args.extend(current);
            Ok(args)
        }
    }
}
