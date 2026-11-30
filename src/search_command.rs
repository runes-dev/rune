use std::process::Command as ProcessCommand;

const SCRIPT: &str = r#"import json, os, sys, urllib.parse, urllib.request
name = sys.argv[1]
try:
    fixture = os.environ.get("RUNE_SEARCH_JSON")
    if fixture:
        with open(fixture, encoding="utf-8") as handle:
            data = json.load(handle)
    else:
        url = "https://pypi.org/pypi/" + urllib.parse.quote(name, safe="") + "/json"
        with urllib.request.urlopen(url, timeout=10) as response:
            data = json.load(response)
    info = data["info"]
    print(f"{info['name']} {info['version']}: {info.get('summary') or ''}")
except Exception as error:
    print(f"rune search: {error}", file=sys.stderr)
    sys.exit(1)
"#;

pub fn arguments(query: &str) -> Vec<String> {
    vec!["-c".to_string(), SCRIPT.to_string(), query.to_string()]
}

pub fn run(query: &str) -> Result<(), String> {
    let interpreter = crate::test_command::interpreter(std::env::var("RUNE_PYTHON").ok());
    let status = ProcessCommand::new(interpreter)
        .args(arguments(query))
        .status()
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("search failed".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arguments_select_the_script_and_query() {
        let arguments = arguments("requests");
        assert_eq!(arguments[0], "-c");
        assert!(arguments[1].contains("pypi.org"));
        assert_eq!(arguments[2], "requests");
    }
}
