use crate::gpu::{Kind, Metrics, add, ms};

// PresentMon exports a single record per line. Handle quoted commas and escaped quotes.
fn fields(line: &str) -> Result<Vec<String>, String> {
    let mut fields = vec![];
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' if quoted => {
                quoted = false;
                closed = true;
            }
            '"' if field.is_empty() && !closed => quoted = true,
            ',' if !quoted => {
                fields.push(std::mem::take(&mut field));
                closed = false;
            }
            _ if quoted || (!closed && c != '"') => field.push(c),
            _ => return Err("invalid quote in PresentMon CSV".into()),
        }
    }
    if quoted {
        return Err("unclosed quote in PresentMon CSV".into());
    }
    fields.push(field);
    Ok(fields)
}

pub fn import(source: &str, pid: Option<u32>, out: &mut Metrics) -> Result<(), String> {
    let mut lines = source.trim_start_matches('\u{feff}').lines();
    let header = fields(lines.next().ok_or("empty PresentMon CSV")?)?;
    let index = |name| header.iter().position(|h| h == name);
    let (app, process, chain) = (
        index("Application").ok_or("missing PresentMon Application")?,
        index("ProcessID").ok_or("missing PresentMon ProcessID")?,
        index("SwapChainAddress").ok_or("missing PresentMon SwapChainAddress")?,
    );
    let present = index("MsBetweenPresents");
    let display = index("MsBetweenDisplayChange");
    if present.is_none() && display.is_none() {
        return Err("PresentMon CSV needs MsBetweenPresents or MsBetweenDisplayChange; export the timing columns".into());
    }
    let dropped = index("Dropped");
    let mut count = 0;
    for (n, line) in lines
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
    {
        let row = fields(line).map_err(|e| format!("PresentMon row {}: {e}", n + 2))?;
        if row.len() != header.len() {
            return Err(format!("PresentMon row {}: column count mismatch", n + 2));
        }
        let row_pid: u32 = row[process]
            .parse()
            .map_err(|_| format!("PresentMon row {}: invalid PID", n + 2))?;
        if pid.is_some_and(|p| p != row_pid) {
            continue;
        }
        let scene = format!("{} (PID {row_pid}, swap chain {})", row[app], row[chain]);
        for (col, kind, label) in [
            (present, Kind::Present, "PresentMon presents"),
            (display, Kind::Display, "PresentMon display changes"),
        ] {
            if kind == Kind::Display && dropped.is_some_and(|i| row[i] == "1") {
                continue;
            }
            if let Some(value) = col.and_then(|i| ms(&row[i])).filter(|x| *x > 0.) {
                add(out, &scene, label, kind, value);
                count += 1;
            }
        }
    }
    if count == 0 {
        return Err("no positive PresentMon intervals matched".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uses_independent_swapchains_and_filters_dropped_display_intervals() {
        let mut got = Metrics::new();
        import("Application,ProcessID,SwapChainAddress,MsBetweenPresents,MsBetweenDisplayChange,Dropped\n\"Game, client\",10,0x1,16,17,0\n\"Game, client\",10,0x1,20,33,1\nGame,10,0x2,30,NA,0\nOther,20,0x3,90,91,0", Some(10), &mut got).unwrap();
        assert_eq!(got.len(), 3);
        assert!(got.iter().any(|((s, _, k), v)| s.contains("Game, client")
            && *k == Kind::Display
            && v.samples == vec![17.]));
        assert!(got.iter().any(|((s, _, k), v)| s.contains("0x1")
            && *k == Kind::Present
            && v.samples == vec![16., 20.]));
    }
}
