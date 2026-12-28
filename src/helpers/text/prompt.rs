use std::io::{BufRead, Write};

pub fn ask(
    question: &str,
    reader: &mut impl BufRead,
    writer: &mut impl Write,
) -> std::io::Result<bool> {
    write!(writer, "{question}")?;
    writer.flush()?;
    let mut answer = String::new();
    reader.read_line(&mut answer)?;
    Ok(agree(&answer))
}

pub fn agree(answer: &str) -> bool {
    matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "" | "y" | "yes" | "o" | "oui"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_agree_accepts_yes() {
        assert!(agree("yes\n"));
    }

    #[test]
    fn test_agree_accepts_french_oui() {
        assert!(agree("OUI\n"));
    }

    #[test]
    fn test_agree_rejects_no() {
        assert!(!agree("no\n"));
    }

    #[test]
    fn test_agree_accepts_an_empty_answer() {
        assert!(agree(""));
    }

    #[test]
    fn test_ask_reads_the_answer() {
        let mut input = Cursor::new("y\n");
        let mut output = Vec::new();
        assert!(ask("Activate? ", &mut input, &mut output).unwrap());
    }

    #[test]
    fn test_ask_prints_the_question() {
        let mut input = Cursor::new("n\n");
        let mut output = Vec::new();
        ask("Activate? ", &mut input, &mut output).unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "Activate? ");
    }
}
