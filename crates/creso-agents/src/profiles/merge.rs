//! Three-way merge of `agents.json` as JSON, so entries this build does not know survive.
//!
//! Objects merge key by key, lists of entries with an `id` (accounts, servers) entry by entry,
//! and lists of plain strings as sets. Any other value one side changed is taken as a whole.

use serde_json::{Map, Value};

/// Adds to `raw` what `known` (the settings read from it) has beyond it: defaults that were
/// never written.
pub(super) fn fill_missing(raw: &mut Value, known: &Value) {
    match (raw, known) {
        (Value::Object(raw), Value::Object(known)) => {
            for (key, value) in known {
                match raw.get_mut(key) {
                    Some(present) => fill_missing(present, value),
                    None => {
                        raw.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (Value::Array(raw), Value::Array(known)) if has_ids(known) => {
            for item in known {
                if find(raw, id(item)).is_none() {
                    raw.push(item.clone());
                }
            }
        }
        _ => {}
    }
}

/// Merges the changes from `base` to `ours` into `theirs`. Where both changed one value, `ours`
/// wins, except that an entry one side removed stays removed.
pub(super) fn three_way(
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
) -> Option<Value> {
    if ours == base || ours == theirs {
        return theirs.cloned();
    }
    if theirs == base {
        return ours.cloned();
    }
    let sides = [base, ours, theirs];
    if sides.iter().any(|side| side.is_some_and(Value::is_object))
        && let [Some(base), Some(ours), Some(theirs)] = sides.map(object)
    {
        let merged = merge_objects(&base, &ours, &theirs);
        // An empty object is not written, so a missing one stands for it.
        return (!merged.is_empty()).then_some(Value::Object(merged));
    }
    if sides.iter().any(|side| side.is_some_and(Value::is_array))
        && let [Some(base), Some(ours), Some(theirs)] = sides.map(array)
    {
        let lists = [base, ours, theirs];
        if lists.iter().all(|list| has_ids(list)) {
            return Some(Value::Array(merge_entries(base, ours, theirs)));
        }
        if lists.iter().all(|list| list.iter().all(Value::is_string)) {
            return Some(Value::Array(merge_sets(base, ours, theirs)));
        }
    }
    ours.cloned()
}

fn merge_objects(
    base: &Map<String, Value>,
    ours: &Map<String, Value>,
    theirs: &Map<String, Value>,
) -> Map<String, Value> {
    let mut merged = Map::new();
    for key in theirs.keys().chain(ours.keys()) {
        if !merged.contains_key(key)
            && let Some(value) = three_way(base.get(key), ours.get(key), theirs.get(key))
        {
            merged.insert(key.clone(), value);
        }
    }
    merged
}

fn merge_entries(base: &[Value], ours: &[Value], theirs: &[Value]) -> Vec<Value> {
    let kept = theirs.iter().filter_map(|item| {
        let known = find(base, id(item));
        let own = find(ours, id(item));
        if known.is_some() && own.is_none() {
            return None;
        }
        three_way(known, own, Some(item))
    });
    let added = ours
        .iter()
        .filter(|item| find(base, id(item)).is_none() && find(theirs, id(item)).is_none())
        .cloned();
    kept.chain(added).collect()
}

fn merge_sets(base: &[Value], ours: &[Value], theirs: &[Value]) -> Vec<Value> {
    let kept = theirs
        .iter()
        .filter(|item| ours.contains(item) || !base.contains(item));
    let added = ours
        .iter()
        .filter(|item| !base.contains(item) && !theirs.contains(item));
    kept.chain(added).cloned().collect()
}

/// `value` as an object, with a missing value as an empty one; `None` for any other value.
fn object(value: Option<&Value>) -> Option<Map<String, Value>> {
    match value {
        None => Some(Map::new()),
        Some(Value::Object(map)) => Some(map.clone()),
        Some(_) => None,
    }
}

fn array(value: Option<&Value>) -> Option<&[Value]> {
    match value {
        None => Some(&[]),
        Some(Value::Array(items)) => Some(items),
        Some(_) => None,
    }
}

fn id(item: &Value) -> Option<&str> {
    item.get("id").and_then(Value::as_str)
}

fn has_ids(items: &[Value]) -> bool {
    items.iter().all(|item| id(item).is_some())
}

fn find<'a>(items: &'a [Value], wanted: Option<&str>) -> Option<&'a Value> {
    items.iter().find(|item| id(item) == wanted)
}
