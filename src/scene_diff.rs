//! What changed between two scenes, in the keys of the scene text
//! (`Scene::to_text`, the keys `describe_scene` and `change_scene` use):
//! `de_stop = 2.5 (was 1)`, `[formula 2] power = 4 (was 8)`.  For the
//! log's `scene` lines and the AI assistant.

use crate::scene::Scene;

/// The most changes listed; the rest are counted.
const MOST: usize = 30;

/// The scene text as (where, key, value) in its order: `where` is empty
/// for the global keys, else `formula N` or `light N`.
fn entries(sc: &Scene) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut place = String::new();
    let mut formulas = 0;
    for line in sc.to_text().lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('[') {
            let name = l.trim_matches(|c| c == '[' || c == ']');
            if name == "formula" {
                formulas += 1;
                place = format!("formula {formulas}");
            } else {
                // (a light's number comes with its `slot` line)
                place = name.to_string();
            }
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim().to_string(), v.trim().to_string());
        if place == "light" && k == "slot" {
            place = format!("light {v}");
            continue;
        }
        out.push((place.clone(), k, v));
    }
    out
}

/// A number as people write it (no float noise such as 0.20000000298).
fn tidy_num(t: &str) -> String {
    match t.trim().parse::<f64>() {
        Ok(x) if x.is_finite() && !t.trim().starts_with('#') => {
            let r = format!("{:.6e}", x).parse::<f64>().unwrap_or(x);
            let s = format!("{r}");
            if s.len() > 14 { format!("{r:.6e}") } else { s }
        }
        _ => t.trim().to_string(),
    }
}

/// A value with its numbers tidied.
pub fn tidy(v: &str) -> String {
    v.split(',').map(tidy_num).collect::<Vec<_>>().join(", ")
}

fn deg(a: [f64; 3]) -> String {
    a.iter().map(|x| format!("{:.2}", x)).collect::<Vec<_>>().join(", ")
}

/// The changes from `before` to `after`, one line each.
pub fn changes(before: &Scene, after: &Scene) -> Vec<String> {
    let (a, b) = (entries(before), entries(after));
    let find = |list: &[(String, String, String)], p: &str, k: &str| list.iter().find(|(pp, kk, _)| pp == p && kk == k).map(|e| e.2.clone());
    let name = |p: &str, k: &str| if p.is_empty() { k.to_string() } else { format!("[{p}] {k}") };
    let mut out = Vec::new();
    for (p, k, v) in &b {
        match find(&a, p, k) {
            Some(old) if tidy(&old) == tidy(v) => {}
            Some(old) => {
                if k == "vgrads" {
                    // the view matrix: as the angles of `rotation` when
                    // they give it back
                    match (crate::mcp::view_angles(before), crate::mcp::view_angles(after)) {
                        (Some(x), Some(y)) => out.push(format!("rotation = {} (was {})", deg(y), deg(x))),
                        _ => out.push("the view direction (vgrads)".into()),
                    }
                    continue;
                }
                out.push(format!("{} = {} (was {})", name(p, k), tidy(v), tidy(&old)));
            }
            None => out.push(format!("{} = {} (new)", name(p, k), tidy(v))),
        }
    }
    let mut gone: Vec<String> = Vec::new();
    for (p, k, _) in &a {
        if find(&b, p, k).is_some() {
            continue;
        }
        // a whole section gone: said once
        let section_gone = !p.is_empty() && !b.iter().any(|(pp, _, _)| pp == p);
        let what = if section_gone { format!("[{p}]") } else { name(p, k) };
        if !gone.contains(&what) {
            gone.push(what);
        }
    }
    for g in gone {
        out.push(format!("{g} removed"));
    }
    out
}

/// The global keys that differ, as `key = value` lines (`after`'s
/// values, exactly) that `Scene::apply` takes: what turns `before` into
/// `after` outside the formula and light sections.
pub fn assignments(before: &Scene, after: &Scene) -> String {
    let a = entries(before);
    let mut out = Vec::new();
    for (p, k, v) in entries(after) {
        if !p.is_empty() {
            continue;
        }
        let same = a.iter().any(|(pp, kk, vv)| pp.is_empty() && *kk == k && tidy(vv) == tidy(&v));
        if !same {
            out.push(format!("{k} = {v}"));
        }
    }
    out.join("\n")
}

/// A short fingerprint of a scene: equal scenes, equal fingerprints (the
/// picture panel asks the window for it to see whether anything changed).
pub fn fingerprint(sc: &Scene) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sc.to_text().hash(&mut h);
    format!("{:016x}", h.finish())
}

/// The changes as one line for the log (`; ` between them), at most
/// `MOST` listed.
pub fn line(ch: &[String]) -> String {
    let mut t = ch.iter().take(MOST).cloned().collect::<Vec<_>>().join("; ");
    if ch.len() > MOST {
        t.push_str(&format!("; and {} more", ch.len() - MOST));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_in_the_keys_of_the_scene_text() {
        let a = Scene::parse("width = 320\nheight = 200\nde_stop = 1\nraystep = 0.5\n[formula]\nname = Integer Power\npower = 8\n[light]\ncolor = #ff8000\n").unwrap();
        assert!(changes(&a, &a).is_empty());
        let b = a.clone().apply("de_stop = 2.5\nraystep = 0.2\nsmooth_normals = 3").unwrap();
        let ch = changes(&a, &b);
        assert!(ch.contains(&"de_stop = 2.5 (was 1)".to_string()), "{ch:?}");
        assert!(ch.contains(&"raystep = 0.2 (was 0.5)".to_string()), "{ch:?}");
        assert!(ch.contains(&"smooth_normals = 3 (was 0)".to_string()), "{ch:?}");
        assert_eq!(ch.len(), 3, "{ch:?}");
        let c = Scene::parse(&a.to_text().replace("power = 8", "power = 4")).unwrap();
        assert_eq!(changes(&a, &c), vec!["[formula 1] integer power = 4 (was 8)".to_string()]);
        assert_eq!(tidy("0.20000000298023224, 1"), "0.2, 1");
        assert_eq!(tidy("#FF8000"), "#FF8000");
        // the global keys as lines that give `b` back
        let lines = assignments(&a, &b);
        assert!(lines.contains("de_stop = 2.5") && !lines.contains("power"), "{lines}");
        assert_eq!(fingerprint(&a.clone().apply(&lines).unwrap()), fingerprint(&b));
        assert_ne!(fingerprint(&a), fingerprint(&b));
        assert_eq!(assignments(&a, &c), "");
    }
}
