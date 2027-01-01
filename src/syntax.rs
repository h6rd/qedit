use eframe::egui::{text::{ByteIndex, LayoutJob}, Color32, FontId, TextFormat};

const PY: &str = "False None True and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield self match case";
const JS: &str = "async await break case catch class const continue default delete do else export extends false finally for from function if import in instanceof let new null of return super switch this throw true try typeof undefined var void while yield";

pub fn highlight(code: &str, ext: &str, dark: bool, plain: Color32, size: f32) -> LayoutJob {
    let pick = |d: (u8, u8, u8), l: (u8, u8, u8)| { let c = if dark { d } else { l }; Color32::from_rgb(c.0, c.1, c.2) };
    let keyword = pick((198, 146, 233), (136, 32, 168));
    let string = pick((152, 195, 121), (24, 120, 50));
    let number = pick((229, 165, 100), (170, 85, 0));
    let comment = pick((125, 132, 145), (120, 125, 135));
    let tag = pick((97, 175, 239), (20, 90, 190));
    let html = matches!(ext, "html" | "htm" | "xml" | "svg");
    let words = match ext { "py" => PY, "js" | "mjs" | "ts" | "json" => JS, _ => "" };

    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut i = 0;
    while i < code.len() {
        let rest = &code[i..];
        let c = rest.chars().next().unwrap_or(' ');
        let until = |from: usize, end: &str| rest[from..].find(end).map_or(rest.len(), |p| p + from + end.len());
        let line = || rest.find('\n').unwrap_or(rest.len());
        let word = |extra: char| rest.find(|x: char| !(x.is_alphanumeric() || x == '_' || x == extra)).unwrap_or(rest.len());
        let (len, color) = if html && rest.starts_with("<!--") {
            (until(4, "-->"), comment)
        } else if !html && ext != "py" && rest.starts_with("/*") {
            (until(2, "*/"), comment)
        } else if (ext == "py" && c == '#') || (matches!(ext, "js" | "mjs" | "ts") && rest.starts_with("//")) {
            (line(), comment)
        } else if ext == "py" && (rest.starts_with("\"\"\"") || rest.starts_with("'''")) {
            (until(3, &rest[..3]), string)
        } else if c == '"' || c == '\'' || c == '`' {
            let mut escaped = false;
            let mut end = rest.len();
            for (p, x) in rest.char_indices().skip(1) {
                if x == '\n' && c != '`' { end = p; break; }
                if x == c && !escaped { end = p + 1; break; }
                escaped = x == '\\' && !escaped;
            }
            if html && c == '\'' && !code[..i].ends_with('=') { (1, plain) } else { (end, string) }
        } else if html && c == '<' {
            let skip = if rest.starts_with("</") || rest.starts_with("<!") { 2 } else { 1 };
            let n = rest[skip..].find(|x: char| !(x.is_alphanumeric() || x == '-')).map_or(rest.len(), |p| p + skip);
            (n, tag)
        } else if c.is_alphabetic() || c == '_' {
            let n = word(if ext == "css" { '-' } else { '_' });
            let w = &rest[..n];
            let color = if words.split(' ').any(|k| k == w) { keyword }
                else if ext == "css" && rest[n..].starts_with(':') { tag }
                else if rest[n..].starts_with('(') { tag }
                else { plain };
            (n, color)
        } else if c.is_ascii_digit() {
            (word('.'), number)
        } else {
            (c.len_utf8(), plain)
        };
        match job.sections.last_mut() {
            Some(last) if last.format.color == color => {
                job.text.push_str(&rest[..len]);
                last.byte_range.end = ByteIndex(job.text.len());
            }
            _ => job.append(&rest[..len], 0.0, TextFormat::simple(FontId::monospace(size), color)),
        }
        i += len;
    }
    job
}
