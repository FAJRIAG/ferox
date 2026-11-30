//! Domain Policy — konversi pola glob (`**`, `*`, `?`) menjadi `Regex` ber-anchor `^...$`.

use regex::Regex;

pub fn glob_to_regex(glob: &str) -> Result<Regex, regex::Error> {
    let clean = glob.strip_prefix("./").unwrap_or(glob);
    let segs: Vec<&str> = clean.split('/').collect();
    let mut re = String::from("^");
    for (i, seg) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        if *seg == "**" {
            re.push_str(if last { ".*" } else { "(?:[^/]+/)*" });
        } else {
            for c in seg.chars() {
                match c {
                    '*' => re.push_str("[^/]*"),
                    '?' => re.push_str("[^/]"),
                    _ => re.push_str(&regex::escape(&c.to_string())),
                }
            }
            if !last {
                re.push('/');
            }
        }
    }
    re.push('$');
    Regex::new(&re)
}
