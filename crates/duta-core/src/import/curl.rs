//! Parsing a `curl …` command line (as copied from a browser's dev tools or a
//! README) into a request.

use indexmap::IndexMap;

use super::slug;
use crate::model::{Body, Method, RequestSpec, Scalar};

/// A parsed cURL command.
#[derive(Debug, Clone, PartialEq)]
pub struct CurlRequest {
    pub spec: RequestSpec,
    /// A suggested request name from the method and path (`post_users`).
    pub name: String,
    /// Options that were ignored or approximated, one line each.
    pub notes: Vec<String>,
}

/// True if `text` looks like a cURL command.
pub fn looks_like_curl(text: &str) -> bool {
    let t = text.trim_start();
    t.len() > 5 && t[..5].eq_ignore_ascii_case("curl ")
}

/// Headers that the HTTP client sets itself; copying them from a browser would
/// only cause trouble (a wrong length, an encoding the client can't decode).
const DROPPED_HEADERS: [&str; 4] = ["content-length", "host", "accept-encoding", "connection"];

/// Flags that take no value and change nothing for duta.
const IGNORED_FLAGS: [&str; 14] = [
    "--compressed",
    "-s",
    "--silent",
    "-S",
    "--show-error",
    "-L",
    "--location",
    "-v",
    "--verbose",
    "-i",
    "--include",
    "-f",
    "--fail",
    "--globoff",
];

/// Flags that take a value we don't use.
const IGNORED_WITH_VALUE: [&str; 6] = [
    "-o",
    "--output",
    "--connect-timeout",
    "-w",
    "--write-out",
    "--retry",
];

pub fn parse(command: &str) -> Result<CurlRequest, String> {
    let words = split(command)?;
    let mut words = words.into_iter();
    match words.next() {
        Some(w) if w.eq_ignore_ascii_case("curl") => {}
        _ => return Err("not a curl command".into()),
    }

    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut data: Vec<String> = Vec::new();
    let mut json_data: Option<String> = None;
    let mut form: Vec<(String, String)> = Vec::new();
    let mut get = false;
    let mut head = false;
    let mut timeout_ms = None;
    let mut notes: Vec<String> = Vec::new();

    let mut args: Vec<String> = words.collect();
    args.reverse(); // pop from the front
    let next = |args: &mut Vec<String>, flag: &str| -> Result<String, String> {
        args.pop().ok_or_else(|| format!("{flag} needs a value"))
    };
    while let Some(arg) = args.pop() {
        // `--flag=value` and attached short values (`-XPOST`, `-HAccept:x`).
        let (flag, attached) = split_flag(&arg);
        let value = |args: &mut Vec<String>| match &attached {
            Some(v) => Ok(v.clone()),
            None => next(args, flag),
        };
        match flag {
            "-X" | "--request" => method = Some(value(&mut args)?.to_uppercase()),
            "-H" | "--header" => {
                let h = value(&mut args)?;
                match h.split_once(':') {
                    Some((k, v)) => headers.push((k.trim().to_owned(), v.trim().to_owned())),
                    None => notes.push(format!("header {h:?} has no ':' and was skipped")),
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" => {
                let d = value(&mut args)?;
                if d.starts_with('@') && flag != "--data-raw" {
                    notes.push(format!(
                        "{flag} {d}: reading the body from a file is not supported"
                    ));
                } else {
                    data.push(d);
                }
            }
            "--data-urlencode" => {
                let d = value(&mut args)?;
                // name=content: the content is sent encoded; keep it decoded here,
                // since duta encodes form values itself.
                data.push(d);
            }
            "--json" => json_data = Some(value(&mut args)?),
            "-F" | "--form" | "--form-string" => {
                let f = value(&mut args)?;
                match f.split_once('=') {
                    Some((k, v)) if v.starts_with('@') || v.starts_with('<') => {
                        notes.push(format!("form field {k}: file uploads are not supported"));
                    }
                    Some((k, v)) => form.push((k.to_owned(), v.to_owned())),
                    None => notes.push(format!("form field {f:?} has no '=' and was skipped")),
                }
            }
            "-u" | "--user" => {
                let creds = value(&mut args)?;
                headers.push((
                    "Authorization".into(),
                    format!("Basic {}", base64(creds.as_bytes())),
                ));
            }
            "-A" | "--user-agent" => headers.push(("User-Agent".into(), value(&mut args)?)),
            "-e" | "--referer" => headers.push(("Referer".into(), value(&mut args)?)),
            "-b" | "--cookie" => {
                let c = value(&mut args)?;
                if c.contains('=') {
                    headers.push(("Cookie".into(), c));
                } else {
                    notes.push(format!("cookie file {c}: not supported"));
                }
            }
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            "-m" | "--max-time" => {
                let secs = value(&mut args)?;
                match secs.parse::<f64>() {
                    Ok(s) if s > 0.0 => timeout_ms = Some((s * 1000.0) as u64),
                    _ => notes.push(format!("--max-time {secs}: not a number of seconds")),
                }
            }
            "--url" => url = Some(value(&mut args)?),
            "-k" | "--insecure" => {
                notes.push("-k / --insecure: duta always checks TLS certificates".into())
            }
            f if IGNORED_FLAGS.contains(&f) => {}
            f if IGNORED_WITH_VALUE.contains(&f) => {
                value(&mut args)?;
            }
            // Combined short flags such as -sSL.
            f if f.starts_with('-')
                && !f.starts_with("--")
                && f.len() > 2
                && f[1..]
                    .chars()
                    .all(|c| IGNORED_FLAGS.contains(&format!("-{c}").as_str())) => {}
            f if f.starts_with('-') && f.len() > 1 => {
                notes.push(format!("option {f} is not supported and was ignored"));
            }
            _ if url.is_none() => url = Some(arg.clone()),
            _ => notes.push(format!("extra argument {arg:?} ignored")),
        }
    }

    let url = url.ok_or("the curl command has no URL")?;
    let (base, mut query) = split_query(&url);

    // The body, and with -G the data goes into the query instead.
    let content_type = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.to_lowercase());
    let mut body = None;
    if let Some(j) = &json_data {
        body = Some(match serde_json::from_str(j) {
            Ok(v) => Body::Json(v),
            Err(_) => Body::Text(j.clone()),
        });
        if !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("accept"))
        {
            headers.push(("Accept".into(), "application/json".into()));
        }
    } else if !form.is_empty() {
        notes.push("multipart form (-F) is sent as a URL-encoded form".into());
        body = Some(Body::Form(
            form.into_iter().map(|(k, v)| (k, Scalar(v))).collect(),
        ));
    } else if !data.is_empty() {
        let joined = data.join("&");
        if get {
            for (k, v) in pairs(&joined) {
                query.insert(k, Scalar(v));
            }
        } else {
            body = Some(data_body(&joined, content_type.as_deref()));
        }
    }
    // Drop the Content-Type duta sets itself for JSON and form bodies.
    if matches!(body, Some(Body::Json(_)) | Some(Body::Form(_))) {
        headers.retain(|(k, v)| {
            !(k.eq_ignore_ascii_case("content-type")
                && (v.contains("json") || v.contains("x-www-form-urlencoded")))
        });
    }

    let method = match method {
        Some(m) => Method::ALL
            .into_iter()
            .find(|x| x.as_str() == m)
            .ok_or_else(|| format!("method {m} is not supported"))?,
        None if head => Method::Head,
        None if body.is_some() => Method::Post,
        None => Method::Get,
    };

    let mut header_map = IndexMap::new();
    for (k, v) in headers {
        if !DROPPED_HEADERS.contains(&k.to_lowercase().as_str()) {
            header_map.insert(k, Scalar(v));
        }
    }

    let name = suggested_name(method, &base);
    Ok(CurlRequest {
        spec: RequestSpec {
            name: None,
            description: None,
            method,
            url: base,
            query,
            headers: header_map,
            body,
            capture: IndexMap::new(),
            timeout_ms,
        },
        name,
        notes,
    })
}

/// `--flag=value` → (`--flag`, `value`); `-XPOST` → (`-X`, `POST`).
fn split_flag(arg: &str) -> (&str, Option<String>) {
    if let Some(rest) = arg.strip_prefix("--") {
        if let Some((f, v)) = rest.split_once('=') {
            return (&arg[..f.len() + 2], Some(v.to_owned()));
        }
        return (arg, None);
    }
    let takes_value = [
        "-X", "-H", "-d", "-F", "-u", "-A", "-e", "-b", "-m", "-o", "-w",
    ];
    if arg.len() > 2 && takes_value.contains(&&arg[..2]) {
        return (&arg[..2], Some(arg[2..].to_owned()));
    }
    (arg, None)
}

/// A JSON body if it parses as an object or array; a form for `k=v&…` data
/// (curl's default content type); else text.
fn data_body(data: &str, content_type: Option<&str>) -> Body {
    let json_ct = content_type.is_some_and(|ct| ct.contains("json"));
    let trimmed = data.trim_start();
    if json_ct || trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str(data) {
            return Body::Json(v);
        }
        return Body::Text(data.to_owned());
    }
    let form_ct = content_type.is_none_or(|ct| ct.contains("x-www-form-urlencoded"));
    let looks_form = !data.is_empty()
        && data.split('&').all(|p| {
            p.split_once('=')
                .is_some_and(|(k, _)| !k.is_empty() && !k.contains(' '))
        });
    if form_ct && looks_form {
        return Body::Form(
            pairs(data)
                .into_iter()
                .map(|(k, v)| (k, Scalar(v)))
                .collect(),
        );
    }
    Body::Text(data.to_owned())
}

/// `https://x/a?b=1&c=%20` → (`https://x/a`, {b: 1, c: " "}).
fn split_query(url: &str) -> (String, IndexMap<String, Scalar>) {
    let (url, _fragment) = url.split_once('#').unwrap_or((url, ""));
    match url.split_once('?') {
        Some((base, q)) => (
            base.to_owned(),
            pairs(q).into_iter().map(|(k, v)| (k, Scalar(v))).collect(),
        ),
        None => (url.to_owned(), IndexMap::new()),
    }
}

/// Decoded `k=v` pairs from `a=1&b=x%20y`.
fn pairs(s: &str) -> Vec<(String, String)> {
    s.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// Percent-decoding (and `+` as a space), leaving invalid sequences as they are.
fn decode(s: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

fn suggested_name(method: Method, url: &str) -> String {
    let path = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split_once('/')
        .map_or("", |(_, path)| path);
    let words: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    slug(&format!("{} {}", method.as_str(), words.join(" ")), '_')
}

/// Splits a shell command into words: single quotes, double quotes (with `\`
/// escapes), `$'…'` (ANSI-C quotes, as Chrome copies), `\` escapes and
/// line continuations.
fn split(command: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = command.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' if chars.get(i + 1) == Some(&'\n') => i += 1, // continuation
            '\\' if chars.get(i + 1) == Some(&'\r') && chars.get(i + 2) == Some(&'\n') => i += 2,
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\\' => {
                if let Some(&n) = chars.get(i + 1) {
                    word.push(n);
                    i += 1;
                }
                in_word = true;
            }
            '\'' => {
                let end = (i + 1..chars.len())
                    .find(|&j| chars[j] == '\'')
                    .ok_or("unclosed ' quote")?;
                word.extend(&chars[i + 1..end]);
                i = end;
                in_word = true;
            }
            '$' if chars.get(i + 1) == Some(&'\'') => {
                let mut j = i + 2;
                loop {
                    match chars.get(j) {
                        None => return Err("unclosed $' quote".into()),
                        Some('\'') => break,
                        Some('\\') => {
                            let (ch, used) = ansi_escape(&chars[j + 1..]);
                            word.push_str(&ch);
                            j += 1 + used;
                        }
                        Some(&ch) => {
                            word.push(ch);
                            j += 1;
                        }
                    }
                }
                i = j;
                in_word = true;
            }
            '"' => {
                let mut j = i + 1;
                loop {
                    match chars.get(j) {
                        None => return Err("unclosed \" quote".into()),
                        Some('"') => break,
                        Some('\\') if matches!(chars.get(j + 1), Some('"' | '\\' | '$' | '`')) => {
                            word.push(chars[j + 1]);
                            j += 2;
                        }
                        Some('\\') if chars.get(j + 1) == Some(&'\n') => j += 2,
                        Some(&ch) => {
                            word.push(ch);
                            j += 1;
                        }
                    }
                }
                i = j;
                in_word = true;
            }
            c => {
                word.push(c);
                in_word = true;
            }
        }
        i += 1;
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

/// One `\x` escape inside `$'…'`: the text and how many characters it used.
fn ansi_escape(rest: &[char]) -> (String, usize) {
    match rest.first() {
        Some('n') => ("\n".into(), 1),
        Some('t') => ("\t".into(), 1),
        Some('r') => ("\r".into(), 1),
        Some('\\') => ("\\".into(), 1),
        Some('\'') => ("'".into(), 1),
        Some('"') => ("\"".into(), 1),
        Some('u') | Some('x') => {
            let max = if rest[0] == 'u' { 4 } else { 2 };
            let hex: String = rest[1..]
                .iter()
                .take(max)
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                Some(ch) => (ch.to_string(), 1 + hex.len()),
                None => (format!("\\{}", rest[0]), 1),
            }
        }
        Some(&c) => (format!("\\{c}"), 1),
        None => ("\\".into(), 0),
    }
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                TABLE[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn q(r: &CurlRequest) -> Vec<(&str, &str)> {
        r.spec
            .query
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect()
    }

    #[test]
    fn simple_get_with_query() {
        let r = parse("curl 'https://api.example.com/v1/users?page=2&q=a%20b+c'").unwrap();
        assert_eq!(r.spec.method, Method::Get);
        assert_eq!(r.spec.url, "https://api.example.com/v1/users");
        assert_eq!(q(&r), [("page", "2"), ("q", "a b c")]);
        assert_eq!(r.name, "get_v1_users");
        assert!(r.notes.is_empty());
    }

    #[test]
    fn chrome_copy_as_curl_bash() {
        let cmd = r#"curl 'https://api.example.com/todos' \
  -H 'accept: application/json' \
  -H 'authorization: Bearer abc.def' \
  -H 'content-type: application/json' \
  -H 'content-length: 27' \
  -H 'accept-encoding: gzip, deflate, br, zstd' \
  --data-raw $'{"title":"it\'s done","n":1}' \
  --compressed"#;
        let r = parse(cmd).unwrap();
        assert_eq!(r.spec.method, Method::Post, "data implies POST");
        assert_eq!(
            r.spec.body,
            Some(Body::Json(json!({"title": "it's done", "n": 1})))
        );
        let headers: Vec<_> = r.spec.headers.keys().map(String::as_str).collect();
        assert_eq!(
            headers,
            ["accept", "authorization"],
            "content-type/length/encoding dropped"
        );
        assert_eq!(r.name, "post_todos");
        assert!(r.notes.is_empty(), "{:?}", r.notes);
    }

    #[test]
    fn methods_forms_and_auth() {
        let r = parse("curl -XPUT -u ann:secret https://x.test/a -d 'name=Ann+Lee&age=3'").unwrap();
        assert_eq!(r.spec.method, Method::Put);
        assert_eq!(
            r.spec.headers["Authorization"].as_str(),
            "Basic YW5uOnNlY3JldA=="
        );
        assert!(matches!(&r.spec.body, Some(Body::Form(f))
            if f["name"].as_str() == "Ann Lee" && f["age"].as_str() == "3"));

        let r = parse(r#"curl --request=DELETE "https://x.test/items/7""#).unwrap();
        assert_eq!(r.spec.method, Method::Delete);
        assert_eq!(r.spec.url, "https://x.test/items/7");
    }

    #[test]
    fn get_with_data_goes_to_the_query() {
        let r = parse("curl -G https://x.test/search --data-urlencode 'q=hello world' -d limit=5")
            .unwrap();
        assert_eq!(r.spec.method, Method::Get);
        assert_eq!(q(&r), [("q", "hello world"), ("limit", "5")]);
        assert_eq!(r.spec.body, None);
    }

    #[test]
    fn json_flag_text_and_timeouts() {
        let r = parse(r#"curl --json '{"a":1}' https://x.test/j --max-time 2.5"#).unwrap();
        assert_eq!(r.spec.body, Some(Body::Json(json!({"a": 1}))));
        assert_eq!(r.spec.headers["Accept"].as_str(), "application/json");
        assert_eq!(r.spec.timeout_ms, Some(2500));

        let r =
            parse("curl https://x.test/t -H 'Content-Type: text/plain' -d 'just text'").unwrap();
        assert_eq!(r.spec.body, Some(Body::Text("just text".into())));
        assert_eq!(r.spec.headers["Content-Type"].as_str(), "text/plain");
    }

    #[test]
    fn unsupported_things_are_noted() {
        let r = parse("curl -k -sSL --proxy http://p:1 -F file=@a.png -F name=x https://x.test/up")
            .unwrap();
        assert!(matches!(&r.spec.body, Some(Body::Form(f)) if f.len() == 1));
        let notes = r.notes.join("\n");
        assert!(notes.contains("--insecure"), "{notes}");
        assert!(notes.contains("option --proxy is not supported"), "{notes}");
        assert!(notes.contains("file uploads are not supported"), "{notes}");
        assert!(
            !notes.contains("-sSL"),
            "combined known flags are fine: {notes}"
        );
    }

    #[test]
    fn decoding_is_safe() {
        assert_eq!(decode("a%20b"), "a b");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz"), "%zz");
        assert_eq!(decode("caf%C3%A9"), "café");
        assert_eq!(decode("ü%"), "ü%");
    }

    #[test]
    fn errors() {
        assert!(parse("wget https://x").is_err());
        assert_eq!(
            parse("curl -H 'a: b'").unwrap_err(),
            "the curl command has no URL"
        );
        assert_eq!(parse("curl 'https://x").unwrap_err(), "unclosed ' quote");
        assert!(looks_like_curl("  curl https://x"));
        assert!(looks_like_curl("CURL https://x"));
        assert!(!looks_like_curl("curly"));
    }
}
