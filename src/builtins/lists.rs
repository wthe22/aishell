//! List, record and math builtins.

use super::{call_item, truthy, wants_two, Args, Builtin};
use crate::error::{BalmError, Ctl, Res};
use crate::interp::{contains, index_value, slice_value, Interp};
use crate::reg;
use crate::value::Value;
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::collections::HashSet;

fn next_rand(it: &mut Interp) -> u64 {
    // xorshift64*
    let mut x = it.rng;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    it.rng = x;
    x.wrapping_mul(0x2545F4914F6CDD1D)
}

fn cmp_values(a: &Value, b: &Value, error: &mut Option<String>) -> Ordering {
    match a.compare(b) {
        Ok(o) => o,
        Err(m) => {
            if error.is_none() {
                *error = Some(m);
            }
            Ordering::Equal
        }
    }
}

fn sort_values(a: &Args, items: Vec<Value>, keys: Option<Vec<Value>>) -> Res<Vec<Value>> {
    let mut error: Option<String> = None;
    let sorted = match keys {
        None => {
            let mut items = items;
            items.sort_by(|x, y| cmp_values(x, y, &mut error));
            items
        }
        Some(keys) => {
            let mut pairs: Vec<(Value, Value)> = keys.into_iter().zip(items).collect();
            pairs.sort_by(|x, y| cmp_values(&x.0, &y.0, &mut error));
            pairs.into_iter().map(|p| p.1).collect()
        }
    };
    match error {
        Some(m) => Err(BalmError::new(format!("{}(): {}", a.name, m))
            .kind("type")
            .hint("all items (or keys) must be the same kind: all numbers or all strings")
            .into()),
        None => Ok(sorted),
    }
}

fn extreme(it: &mut Interp, a: &Args, want: Ordering, by: bool) -> Res<Value> {
    let items: Vec<Value> = if by {
        a.arity(2, 2)?;
        a.items(0)?
    } else if a.len() == 1 && matches!(a.get(0), Value::List(_)) {
        a.items(0)?
    } else {
        a.vals.clone()
    };
    if items.is_empty() {
        return a.fail("the list is empty");
    }
    let keys: Vec<Value> = if by {
        let f = a.func(1)?;
        let mut ks = Vec::with_capacity(items.len());
        for (i, x) in items.iter().enumerate() {
            ks.push(call_item(it, &f, x.clone(), i, a.span)?);
        }
        ks
    } else {
        items.clone()
    };
    let mut best = 0usize;
    for i in 1..items.len() {
        let o = keys[i].compare(&keys[best]).map_err(|m| Ctl::from(BalmError::new(format!("{}(): {}", a.name, m)).kind("type")))?;
        if o == want {
            best = i;
        }
    }
    Ok(items[best].clone())
}

fn key_string(v: &Value) -> String {
    v.display()
}

/// A text key that is equal for two values exactly when `==` says they are equal:
/// `1` and `1.0` share a key, and so do records that differ only in field order.
fn equality_key(v: &Value) -> String {
    match v {
        Value::Int(i) => format!("n{}", i),
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 9.0e18 => format!("n{}", *f as i64),
        Value::Float(f) => format!("f{:?}", f),
        Value::Str(s) => format!("s{}:{}", s.len(), s),
        Value::List(l) => {
            let parts: Vec<String> = l.borrow().iter().map(equality_key).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Record(r) => {
            let mut parts: Vec<String> = r.borrow().iter().map(|(k, x)| format!("{}:{}={}", k.len(), k, equality_key(x))).collect();
            parts.sort();
            format!("{{{}}}", parts.join(","))
        }
        other => format!("o{}", other.repr()),
    }
}

pub fn register(v: &mut Vec<Builtin>) {
    // ---------------------------------------------------- list building
    reg!(v, "lists", "push", "push(list, ...items) -> list",
        "Append items to the end of a list, in place. Returns the list.\n  let out = []\n  out.push(\"a\")",
        |_it, a| {
            a.arity(1, usize::MAX)?;
            let l = a.list(0)?;
            l.borrow_mut().extend(a.vals[1..].iter().cloned());
            Ok(a.get(0).clone())
        });
    reg!(v, "lists", "pop", "pop(list) -> value",
        "Remove and return the last item of a list. Fails on an empty list.",
        |_it, a| {
            a.arity(1, 1)?;
            match a.list(0)?.borrow_mut().pop() {
                Some(x) => Ok(x),
                None => a.fail("the list is empty"),
            }
        });
    reg!(v, "lists", "insert", "insert(list, index, item) -> list",
        "Insert an item before the given index, in place. Returns the list.\n  xs.insert(0, \"first\")",
        |_it, a| {
            a.arity(3, 3)?;
            let l = a.list(0)?;
            let len = l.borrow().len() as i64;
            let i = a.int(1)?;
            let k = if i < 0 { i + len } else { i };
            if k < 0 || k > len {
                return a.fail(format!("index {} is out of range for a list of length {}", i, len));
            }
            l.borrow_mut().insert(k as usize, a.get(2).clone());
            Ok(a.get(0).clone())
        });
    reg!(v, "lists", "remove", "remove(list, index) | remove(record, key) -> value",
        "Remove an item by index (list) or a field by key (record), in place. Returns the removed value (null if the key was missing).\n  config.remove(\"debug\")",
        |_it, a| {
            a.arity(2, 2)?;
            match a.get(0) {
                Value::List(l) => {
                    let len = l.borrow().len() as i64;
                    let i = a.int(1)?;
                    let k = if i < 0 { i + len } else { i };
                    if k < 0 || k >= len {
                        return a.fail(format!("index {} is out of range for a list of length {}", i, len));
                    }
                    Ok(l.borrow_mut().remove(k as usize))
                }
                Value::Record(r) => Ok(r.borrow_mut().shift_remove(&*a.str(1)?).unwrap_or(Value::Null)),
                _ => a.bad(0, "a list or record"),
            }
        });
    reg!(v, "lists", "concat", "concat(...lists) -> list", "Join several lists into a new list (same as `a + b`).", |_it, a| {
        let mut out = Vec::new();
        for i in 0..a.len() {
            out.extend(a.items(i)?);
        }
        Ok(Value::list(out))
    });
    reg!(v, "lists", "first", "first(list) -> value | null", "First item of a list (or first character of a string); null if empty.", |_it, a| {
        a.arity(1, 1)?;
        Ok(match a.get(0) {
            Value::List(l) => l.borrow().first().cloned().unwrap_or(Value::Null),
            Value::Str(s) => s.chars().next().map(|c| Value::str(c.to_string())).unwrap_or(Value::Null),
            _ => return a.bad(0, "a list or str"),
        })
    });
    reg!(v, "lists", "last", "last(list) -> value | null", "Last item of a list (or last character of a string); null if empty.", |_it, a| {
        a.arity(1, 1)?;
        Ok(match a.get(0) {
            Value::List(l) => l.borrow().last().cloned().unwrap_or(Value::Null),
            Value::Str(s) => s.chars().last().map(|c| Value::str(c.to_string())).unwrap_or(Value::Null),
            _ => return a.bad(0, "a list or str"),
        })
    });
    reg!(v, "lists", "take", "take(list, n) -> list",
        "The first n items (or characters); fewer if there are not that many. Same as `list[..n]` for n >= 0.\nA negative n is an error: to drop items from the end, slice with `list[..-1]`.",
        |_it, a| {
            a.arity(2, 2)?;
            let n = a.int(1)?;
            if n < 0 {
                return a.fail(format!("n must not be negative, got {} (to drop items from the end, slice: list[..{}])", n, n));
            }
            Ok(slice_value(a.get(0), None, Some(&Value::Int(n)), false)?)
        });
    reg!(v, "lists", "skip", "skip(list, n) -> list",
        "Everything after the first n items (or characters). Same as `list[n..]` for n >= 0.\nA negative n is an error: for the last items, slice with `list[-2..]`.",
        |_it, a| {
            a.arity(2, 2)?;
            let n = a.int(1)?;
            if n < 0 {
                return a.fail(format!("n must not be negative, got {} (for the last items, slice: list[{}..])", n, n));
            }
            Ok(slice_value(a.get(0), Some(&Value::Int(n)), None, false)?)
        });
    reg!(v, "lists", "slice", "slice(value, start, end?) -> list | str",
        "Part of a list or string from start up to (not including) end. Negative indexes count from the end.\nSame as `value[start..end]`. Out-of-range bounds are clamped.",
        |_it, a| {
            a.arity(2, 3)?;
            Ok(slice_value(a.get(0), Some(a.get(1)), Some(a.get(2)), false)?)
        });
    reg!(v, "lists", "reverse", "reverse(value) -> list | str", "A reversed copy of a list or string.", |_it, a| {
        a.arity(1, 1)?;
        Ok(match a.get(0) {
            Value::List(l) => Value::list(l.borrow().iter().rev().cloned().collect()),
            Value::Str(s) => Value::str(s.chars().rev().collect::<String>()),
            _ => return a.bad(0, "a list or str"),
        })
    });
    reg!(v, "lists", "sort", "sort(list, key?) -> list",
        "A sorted copy (ascending, stable). `key` is a function that returns the value to sort by.\n  sort([3, 1, 2])                    # [1, 2, 3]\n  files.sort(f => stat(f).size)      # by size\n  people.sort(p => p.name).reverse() # descending",
        |it, a| {
            a.arity(1, 2)?;
            let items = a.items(0)?;
            let keys = match a.opt_func(1)? {
                Some(f) => {
                    let mut ks = Vec::with_capacity(items.len());
                    for (i, x) in items.iter().enumerate() {
                        ks.push(call_item(it, &f, x.clone(), i, a.span)?);
                    }
                    Some(ks)
                }
                None => None,
            };
            Ok(Value::list(sort_values(a, items, keys)?))
        });
    reg!(v, "lists", "sort_by", "sort_by(list, compare) -> list",
        "A sorted copy using a comparator `(a, b) => number`: negative if a comes first, positive if b comes first.\n  versions.sort_by(version_cmp)\n  xs.sort_by((a, b) => b - a)   # descending numbers",
        |it, a| {
            a.arity(2, 2)?;
            let mut items = a.items(0)?;
            let f = a.func(1)?;
            let mut error: Option<Ctl> = None;
            let span = a.span;
            items.sort_by(|x, y| {
                if error.is_some() {
                    return Ordering::Equal;
                }
                match it.call_value(&f, vec![x.clone(), y.clone()], span) {
                    Ok(Value::Int(n)) => n.cmp(&0),
                    Ok(Value::Float(n)) => n.partial_cmp(&0.0).unwrap_or(Ordering::Equal),
                    Ok(other) => {
                        error = Some(
                            BalmError::new(format!("sort_by(): the comparator must return a number, got {}", other.type_name()))
                                .kind("type")
                                .into(),
                        );
                        Ordering::Equal
                    }
                    Err(e) => {
                        error = Some(e);
                        Ordering::Equal
                    }
                }
            });
            match error {
                Some(e) => Err(e),
                None => Ok(Value::list(items)),
            }
        });
    reg!(v, "lists", "unique", "unique(list, key?) -> list",
        "Remove duplicates, keeping the first occurrence of each item (or of each key).\n  unique([1, 2, 1])  # [1, 2]",
        |it, a| {
            a.arity(1, 2)?;
            let items = a.items(0)?;
            let f = a.opt_func(1)?;
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for (i, x) in items.into_iter().enumerate() {
                let k = match &f {
                    Some(f) => equality_key(&call_item(it, f, x.clone(), i, a.span)?),
                    None => equality_key(&x),
                };
                if seen.insert(k) {
                    out.push(x);
                }
            }
            Ok(Value::list(out))
        });
    reg!(v, "lists", "flatten", "flatten(list) -> list",
        "Flatten one level of nested lists.\n  flatten([[1, 2], [3], 4])  # [1, 2, 3, 4]",
        |_it, a| {
            a.arity(1, 1)?;
            let mut out = Vec::new();
            for x in a.items(0)? {
                match &x {
                    Value::List(l) => out.extend(l.borrow().iter().cloned()),
                    _ => out.push(x),
                }
            }
            Ok(Value::list(out))
        });
    reg!(v, "lists", "zip", "zip(...lists) -> list",
        "Pair up items from several lists; stops at the shortest.\nFor a zip archive see zip_names(), read_zip() and unzip(); for an Excel file read_xlsx().\n  zip([1, 2], [\"a\", \"b\"])  # [[1, \"a\"], [2, \"b\"]]",
        |_it, a| {
            a.arity(2, usize::MAX)?;
            let lists: Vec<Vec<Value>> = (0..a.len()).map(|i| a.items(i)).collect::<Res<_>>()?;
            let n = lists.iter().map(|l| l.len()).min().unwrap_or(0);
            Ok(Value::list((0..n).map(|i| Value::list(lists.iter().map(|l| l[i].clone()).collect())).collect()))
        });
    reg!(v, "lists", "enumerate", "enumerate(list, start?) -> list",
        "Pairs of [index, item]. (In a loop, `for i, item in list` is simpler.)\n  enumerate([\"a\", \"b\"], 1)  # [[1, \"a\"], [2, \"b\"]]",
        |_it, a| {
            a.arity(1, 2)?;
            let start = a.opt_int(1)?.unwrap_or(0);
            Ok(Value::list(
                a.items(0)?.into_iter().enumerate().map(|(i, x)| Value::list(vec![Value::Int(start + i as i64), x])).collect(),
            ))
        });
    reg!(v, "lists", "chunk", "chunk(list, size) -> list",
        "Split a list into consecutive pieces of at most `size` items.\n  chunk([1, 2, 3, 4, 5], 2)  # [[1, 2], [3, 4], [5]]",
        |_it, a| {
            a.arity(2, 2)?;
            let n = a.int(1)?;
            if n <= 0 {
                return a.fail("size must be at least 1");
            }
            Ok(Value::list(a.items(0)?.chunks(n as usize).map(|c| Value::list(c.to_vec())).collect()))
        });

    // ----------------------------------------------------- higher order
    reg!(v, "lists", "map", "map(list, fn) -> list",
        "Apply a function to every item and collect the results. The function may take (item) or (item, index).\nOn a record, the function takes (key, value).\n  [1, 2, 3].map(x => x * 2)        # [2, 4, 6]\n  files.map(basename)\n  config.map((k, v) => \"{k}={v}\")",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            let mut out = Vec::new();
            match a.get(0) {
                Value::List(_) => {
                    for (i, x) in a.items(0)?.into_iter().enumerate() {
                        out.push(call_item(it, &f, x, i, a.span)?);
                    }
                }
                Value::Record(r) => {
                    let entries: Vec<(String, Value)> = r.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    for (k, x) in entries {
                        out.push(it.call_value(&f, vec![Value::str(k), x], a.span)?);
                    }
                }
                _ => return a.bad(0, "a list or record"),
            }
            Ok(Value::list(out))
        });
    reg!(v, "lists", "filter", "filter(list, fn) -> list",
        "Keep the items for which the function returns true. On a record, the function takes (key, value) and a record is returned.\n  files.filter(f => f.ends_with(\".rs\"))",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            match a.get(0) {
                Value::List(_) => {
                    let mut out = Vec::new();
                    for (i, x) in a.items(0)?.into_iter().enumerate() {
                        if truthy("filter", call_item(it, &f, x.clone(), i, a.span)?)? {
                            out.push(x);
                        }
                    }
                    Ok(Value::list(out))
                }
                Value::Record(r) => {
                    let entries: Vec<(String, Value)> = r.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    let mut m = IndexMap::new();
                    for (k, x) in entries {
                        if truthy("filter", it.call_value(&f, vec![Value::str(&k), x.clone()], a.span)?)? {
                            m.insert(k, x);
                        }
                    }
                    Ok(Value::record(m))
                }
                _ => a.bad(0, "a list or record"),
            }
        });
    reg!(v, "lists", "reduce", "reduce(list, fn, initial?) -> value",
        "Combine all items into one value with `fn(accumulator, item)`. Without `initial`, starts from the first item.\n  [1, 2, 3].reduce((acc, x) => acc + x, 0)  # 6",
        |it, a| {
            a.arity(2, 3)?;
            let f = a.func(1)?;
            let mut items = a.items(0)?.into_iter();
            let mut acc = if a.len() == 3 {
                a.get(2).clone()
            } else {
                match items.next() {
                    Some(x) => x,
                    None => return a.fail("cannot reduce an empty list without an initial value"),
                }
            };
            for x in items {
                acc = it.call_value(&f, vec![acc, x], a.span)?;
            }
            Ok(acc)
        });
    reg!(v, "lists", "each", "each(list, fn) -> list",
        "Call a function for every item (or (key, value) of a record), for its side effects. Returns the original value.\n  files.each(f => print(f))",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            match a.get(0) {
                Value::List(_) => {
                    for (i, x) in a.items(0)?.into_iter().enumerate() {
                        call_item(it, &f, x, i, a.span)?;
                    }
                }
                Value::Record(r) => {
                    let entries: Vec<(String, Value)> = r.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    for (k, x) in entries {
                        it.call_value(&f, vec![Value::str(k), x], a.span)?;
                    }
                }
                _ => return a.bad(0, "a list or record"),
            }
            Ok(a.get(0).clone())
        });
    reg!(v, "lists", "find", "find(list, fn) -> value | null",
        "The first item for which the function returns true, or null.\n  users.find(u => u.name == \"ada\")",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                if truthy("find", call_item(it, &f, x.clone(), i, a.span)?)? {
                    return Ok(x);
                }
            }
            Ok(Value::Null)
        });
    reg!(v, "lists", "find_index", "find_index(list, fn) -> int | null",
        "The index of the first item for which the function returns true, or null.",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                if truthy("find_index", call_item(it, &f, x, i, a.span)?)? {
                    return Ok(Value::Int(i as i64));
                }
            }
            Ok(Value::Null)
        });
    reg!(v, "lists", "any", "any(list, fn?) -> bool",
        "True if the function returns true for at least one item (or, without a function, if any item is true).\n  lines.any(l => l.contains(\"ERROR\"))",
        |it, a| {
            a.arity(1, 2)?;
            let f = a.opt_func(1)?;
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                let r = match &f {
                    Some(f) => call_item(it, f, x, i, a.span)?,
                    None => x,
                };
                if truthy("any", r)? {
                    return Ok(Value::Bool(true));
                }
            }
            Ok(Value::Bool(false))
        });
    reg!(v, "lists", "all", "all(list, fn?) -> bool",
        "True if the function returns true for every item (true for an empty list).\n  results.all(r => r.ok)",
        |it, a| {
            a.arity(1, 2)?;
            let f = a.opt_func(1)?;
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                let r = match &f {
                    Some(f) => call_item(it, f, x, i, a.span)?,
                    None => x,
                };
                if !truthy("all", r)? {
                    return Ok(Value::Bool(false));
                }
            }
            Ok(Value::Bool(true))
        });
    reg!(v, "lists", "flat_map", "flat_map(list, fn) -> list",
        "Like map(), but each result that is a list is spliced into the output.\n  dirs.flat_map(d => glob(\"{d}/*.rs\"))",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            let mut out = Vec::new();
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                match call_item(it, &f, x, i, a.span)? {
                    Value::List(l) => out.extend(l.borrow().iter().cloned()),
                    other => out.push(other),
                }
            }
            Ok(Value::list(out))
        });
    reg!(v, "lists", "group_by", "group_by(list, fn) -> record",
        "Group items into a record keyed by the function's result (converted to a string).\n  files.group_by(ext)  # {rs: [...], md: [...]}",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            let mut m: IndexMap<String, Vec<Value>> = IndexMap::new();
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                let k = key_string(&call_item(it, &f, x.clone(), i, a.span)?);
                m.entry(k).or_default().push(x);
            }
            Ok(Value::record(m.into_iter().map(|(k, v)| (k, Value::list(v))).collect()))
        });
    reg!(v, "lists", "count_by", "count_by(list, fn?) -> record",
        "Count how often each key occurs (the item itself, or the function's result). Returns {key: count}.\n  words.count_by()            # frequency table\n  files.count_by(ext)         # {rs: 12, md: 3}",
        |it, a| {
            a.arity(1, 2)?;
            let f = a.opt_func(1)?;
            let mut m: IndexMap<String, i64> = IndexMap::new();
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                let k = match &f {
                    Some(f) => key_string(&call_item(it, f, x, i, a.span)?),
                    None => key_string(&x),
                };
                *m.entry(k).or_insert(0) += 1;
            }
            Ok(Value::record(m.into_iter().map(|(k, n)| (k, Value::Int(n))).collect()))
        });
    reg!(v, "lists", "partition", "partition(list, fn) -> [matching, rest]",
        "Split a list in two: items for which the function is true, and the others.\n  let [ok, failed] = results.partition(r => r.ok)",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            let (mut yes, mut no) = (Vec::new(), Vec::new());
            for (i, x) in a.items(0)?.into_iter().enumerate() {
                if truthy("partition", call_item(it, &f, x.clone(), i, a.span)?)? {
                    yes.push(x);
                } else {
                    no.push(x);
                }
            }
            Ok(Value::list(vec![Value::list(yes), Value::list(no)]))
        });
    reg!(v, "lists", "contains", "contains(container, item) -> bool",
        "True if a list contains the item, a string contains the substring, or a record has the key. Same as `item in container`.\n  \"main\" in branches\n  line.contains(\"TODO\")",
        |_it, a| {
            a.arity(2, 2)?;
            Ok(Value::Bool(contains(a.get(0), a.get(1))?))
        });
    reg!(v, "lists", "index_of", "index_of(container, item) -> int | null",
        "Position of an item in a list, or of a substring in a string; null if absent.",
        |_it, a| {
            a.arity(2, 2)?;
            Ok(match a.get(0) {
                Value::List(l) => {
                    l.borrow().iter().position(|x| x.equals(a.get(1))).map(|i| Value::Int(i as i64)).unwrap_or(Value::Null)
                }
                Value::Str(s) => {
                    let sub = a.str(1)?;
                    s.find(&*sub).map(|b| Value::Int(s[..b].chars().count() as i64)).unwrap_or(Value::Null)
                }
                _ => return a.bad(0, "a list or str"),
            })
        });
    reg!(v, "lists", "count", "count(container, item_or_fn) -> int",
        "How many list items equal the value (or satisfy the function); or how many times a substring occurs in a string.\n  lines.count(l => l.starts_with(\"#\"))\n  text.count(\"\\n\")",
        |it, a| {
            a.arity(2, 2)?;
            match a.get(0) {
                Value::Str(s) => {
                    let sub = a.str(1)?;
                    if sub.is_empty() {
                        return a.fail("the substring cannot be empty");
                    }
                    Ok(Value::Int(s.matches(&*sub).count() as i64))
                }
                Value::List(_) => {
                    let items = a.items(0)?;
                    let mut n = 0i64;
                    if a.get(1).is_callable() {
                        let f = a.get(1).clone();
                        for (i, x) in items.into_iter().enumerate() {
                            if truthy("count", call_item(it, &f, x, i, a.span)?)? {
                                n += 1;
                            }
                        }
                    } else {
                        n = items.iter().filter(|x| x.equals(a.get(1))).count() as i64;
                    }
                    Ok(Value::Int(n))
                }
                _ => a.bad(0, "a list or str"),
            }
        });

    // ---------------------------------------------------------- records
    reg!(v, "records", "keys", "keys(record) -> list", "The field names of a record, in insertion order. keys(env) lists environment variables.", |_it, a| {
        a.arity(1, 1)?;
        match a.get(0) {
            Value::Record(r) => Ok(Value::strs(r.borrow().keys())),
            Value::Env => {
                let mut ks: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
                ks.sort();
                Ok(Value::strs(ks))
            }
            _ => a.bad(0, "a record"),
        }
    });
    reg!(v, "records", "values", "values(record) -> list", "The field values of a record, in insertion order.", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::list(a.record(0)?.borrow().values().cloned().collect()))
    });
    reg!(v, "records", "items", "items(record) -> list",
        "The fields of a record as [key, value] pairs. (In a loop, `for key, value in record` is simpler.)",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::list(
                a.record(0)?.borrow().iter().map(|(k, x)| Value::list(vec![Value::str(k), x.clone()])).collect(),
            ))
        });
    reg!(v, "records", "from_items", "from_items(pairs) -> record",
        "Build a record from a list of [key, value] pairs.\n  from_items([[\"a\", 1], [\"b\", 2]])  # {a: 1, b: 2}",
        |_it, a| {
            a.arity(1, 1)?;
            let mut m = IndexMap::new();
            for p in a.items(0)? {
                match &p {
                    Value::List(l) if l.borrow().len() == 2 => {
                        let l = l.borrow();
                        m.insert(l[0].display(), l[1].clone());
                    }
                    _ => return a.fail("every item must be a [key, value] pair"),
                }
            }
            Ok(Value::record(m))
        });
    reg!(v, "records", "has", "has(container, key) -> bool",
        "True if a record has the key, a list has the index, or (for env) the variable is set.\n  if config.has(\"port\") { ... }",
        |_it, a| {
            a.arity(2, 2)?;
            Ok(Value::Bool(match (a.get(0), a.get(1)) {
                (Value::Record(r), Value::Str(k)) => r.borrow().contains_key(&**k),
                (Value::List(l), Value::Int(i)) => {
                    let len = l.borrow().len() as i64;
                    *i >= -len && *i < len
                }
                (Value::Env, Value::Str(k)) => std::env::var_os(&**k).is_some(),
                (Value::Null, _) => false,
                _ => return a.bad(0, "a record (with a str key) or a list (with an int index)"),
            }))
        });
    reg!(v, "records", "get", "get(container, key, default?) -> value",
        "Look up a record key or list index without failing: returns the default (or null) when it is missing.\n  config.get(\"port\", 8080)\n  args.get(0) ?? \"help\"",
        |_it, a| {
            a.arity(2, 3)?;
            let found = match (a.get(0), a.get(1)) {
                (Value::Record(r), Value::Str(k)) => r.borrow().get(&**k).cloned(),
                (Value::List(_), Value::Int(_)) | (Value::Str(_), Value::Int(_)) => index_value(a.get(0), a.get(1)).ok(),
                (Value::Env, Value::Str(k)) => std::env::var(&**k).ok().map(Value::str),
                (Value::Null, _) => None,
                _ => return a.bad(0, "a record (with a str key) or a list (with an int index)"),
            };
            Ok(match found {
                Some(x) if !x.is_null() => x,
                _ => a.get(2).clone(),
            })
        });
    reg!(v, "records", "inc", "inc(record, key, by?) -> number",
        "Add to the number under a key, in place, starting from 0 when the key is not there yet: a counter or a\nrunning total per key, without the `r[k] = r.get(k, 0) + 1` dance. Returns the new number.\n  let seen = {}\n  for w in words { seen.inc(w) }               # like count_by(), but while looping\n  totals.inc(row.shop, float(row.amount))",
        |_it, a| {
            a.arity(2, 3)?;
            let r = a.record(0)?;
            let key = a.str(1)?;
            let by = if a.len() == 3 { a.get(2).clone() } else { Value::Int(1) };
            let now = r.borrow().get(&*key).cloned().unwrap_or(Value::Int(0));
            let sum = match (&now, &by) {
                (Value::Int(x), Value::Int(y)) => match x.checked_add(*y) {
                    Some(n) => Value::Int(n),
                    None => return a.fail("integer overflow"),
                },
                _ => match (now.as_f64(), by.as_f64()) {
                    (Some(x), Some(y)) => Value::Float(x + y),
                    (None, _) => {
                        return Err(super::type_err(format!("inc(): the value under {} is {}, not a number", crate::value::quote_str(&key), now.type_name())))
                    }
                    (_, None) => return a.bad(2, "a number"),
                },
            };
            r.borrow_mut().insert(key.to_string(), sum.clone());
            Ok(sum)
        });
    reg!(v, "records", "push_to", "push_to(record, key, ...items) -> list",
        "Append items to the list under a key, in place, starting a new list when the key is not there yet:\ngrouping while looping. Returns that list. It keeps an item that comes again: for each item once,\nfinish with rec.map_values(unique).\n  let by_ext = {}\n  for f in walk(\".\") { by_ext.push_to(ext(f), f) }   # like group_by(), but while looping",
        |_it, a| {
            a.arity(2, usize::MAX)?;
            let r = a.record(0)?;
            let key = a.str(1)?;
            let list = match r.borrow().get(&*key) {
                None => Value::list(vec![]),
                Some(Value::List(l)) => Value::List(l.clone()),
                Some(other) => {
                    return Err(super::type_err(format!("push_to(): the value under {} is {}, not a list", crate::value::quote_str(&key), other.type_name())))
                }
            };
            if let Value::List(l) = &list {
                l.borrow_mut().extend(a.vals[2..].iter().cloned());
            }
            r.borrow_mut().entry(key.to_string()).or_insert_with(|| list.clone());
            Ok(list)
        });
    reg!(v, "records", "dig", "dig(value, ...path) -> value | null",
        "Follow a path of keys and indexes into nested data; null as soon as a step is missing.\n  dig(response, \"data\", \"items\", 0, \"name\")",
        |_it, a| {
            a.arity(1, usize::MAX)?;
            let mut cur = a.get(0).clone();
            for step in &a.vals[1..] {
                let next = match (&cur, step) {
                    (Value::Record(r), Value::Str(k)) => r.borrow().get(&**k).cloned(),
                    (Value::List(_), Value::Int(_)) => index_value(&cur, step).ok(),
                    _ => None,
                };
                match next {
                    Some(x) => cur = x,
                    None => return Ok(Value::Null),
                }
            }
            Ok(cur)
        });
    reg!(v, "records", "merge", "merge(...records) -> record",
        "Combine records into a new one; later records win. Same as `{...a, ...b}`.\n  let opts = merge(defaults, overrides)",
        |_it, a| {
            let mut m = IndexMap::new();
            for i in 0..a.len() {
                if a.get(i).is_null() {
                    continue;
                }
                for (k, x) in a.record(i)?.borrow().iter() {
                    m.insert(k.clone(), x.clone());
                }
            }
            Ok(Value::record(m))
        });
    reg!(v, "records", "pick", "pick(record, keys) -> record",
        "A new record with only the listed keys (missing keys are skipped).\n  user.pick([\"name\", \"email\"])",
        |_it, a| {
            a.arity(2, 2)?;
            let r = a.record(0)?;
            let r = r.borrow();
            let mut m = IndexMap::new();
            for k in a.items(1)? {
                let k = k.display();
                if let Some(x) = r.get(&k) {
                    m.insert(k, x.clone());
                }
            }
            Ok(Value::record(m))
        });
    reg!(v, "records", "omit", "omit(record, keys) -> record",
        "A new record without the listed keys.\n  user.omit([\"password\"])",
        |_it, a| {
            a.arity(2, 2)?;
            let drop: Vec<String> = a.items(1)?.iter().map(|k| k.display()).collect();
            let r = a.record(0)?;
            let m: IndexMap<String, Value> =
                r.borrow().iter().filter(|(k, _)| !drop.contains(k)).map(|(k, x)| (k.clone(), x.clone())).collect();
            Ok(Value::record(m))
        });
    reg!(v, "records", "map_values", "map_values(record, fn) -> record",
        "A new record with the same keys and each value transformed by `fn(value)` (or `fn(value, key)`).\n  sizes.map_values(n => n / 1024)",
        |it, a| {
            a.arity(2, 2)?;
            let f = a.func(1)?;
            let two = wants_two(&f);
            let entries: Vec<(String, Value)> = a.record(0)?.borrow().iter().map(|(k, x)| (k.clone(), x.clone())).collect();
            let mut m = IndexMap::new();
            for (k, x) in entries {
                let args = if two { vec![x, Value::str(&k)] } else { vec![x] };
                let r = it.call_value(&f, args, a.span)?;
                m.insert(k, r);
            }
            Ok(Value::record(m))
        });

    // ------------------------------------------------------------- math
    reg!(v, "math", "sum", "sum(list) -> number", "Sum of a list of numbers (0 for an empty list).\n  sum(files.map(f => stat(f).size))", |_it, a| {
        a.arity(1, 1)?;
        let mut int_sum: i64 = 0;
        let mut float_sum: f64 = 0.0;
        let mut is_float = false;
        for x in a.items(0)? {
            match x {
                Value::Int(i) if !is_float => match int_sum.checked_add(i) {
                    Some(s) => int_sum = s,
                    None => {
                        is_float = true;
                        float_sum = int_sum as f64 + i as f64;
                    }
                },
                Value::Int(i) => float_sum += i as f64,
                Value::Float(f) => {
                    if !is_float {
                        is_float = true;
                        float_sum = int_sum as f64;
                    }
                    float_sum += f;
                }
                other => return a.fail(format!("every item must be a number, found {}", other.type_name())),
            }
        }
        Ok(if is_float { Value::Float(float_sum) } else { Value::Int(int_sum) })
    });
    reg!(v, "math", "avg", "avg(list) -> float", "Average of a list of numbers. Fails on an empty list.", |_it, a| {
        a.arity(1, 1)?;
        let items = a.items(0)?;
        if items.is_empty() {
            return a.fail("the list is empty");
        }
        let mut total = 0.0;
        for x in &items {
            total += x.as_f64().ok_or_else(|| super::type_err(format!("avg(): every item must be a number, found {}", x.type_name())))?;
        }
        Ok(Value::Float(total / items.len() as f64))
    });
    reg!(v, "math", "min", "min(list) | min(a, b, ...) -> value", "The smallest item. Fails on an empty list.\n  min(3, 1, 2)  # 1", |it, a| {
        extreme(it, a, Ordering::Less, false)
    });
    reg!(v, "math", "max", "max(list) | max(a, b, ...) -> value", "The largest item. Fails on an empty list.\n  max(sizes)", |it, a| {
        extreme(it, a, Ordering::Greater, false)
    });
    reg!(v, "math", "min_by", "min_by(list, fn) -> value", "The item with the smallest key.\n  files.min_by(f => stat(f).modified)  # oldest file", |it, a| {
        extreme(it, a, Ordering::Less, true)
    });
    reg!(v, "math", "max_by", "max_by(list, fn) -> value", "The item with the largest key.\n  files.max_by(f => stat(f).size)  # biggest file", |it, a| {
        extreme(it, a, Ordering::Greater, true)
    });
    reg!(v, "math", "abs", "abs(number) -> number", "Absolute value.", |_it, a| {
        a.arity(1, 1)?;
        match a.get(0) {
            Value::Int(i) => i.checked_abs().map(Value::Int).ok_or_else(|| BalmError::new("integer overflow").kind("math").into()),
            Value::Float(f) => Ok(Value::Float(f.abs())),
            _ => a.bad(0, "a number"),
        }
    });
    reg!(v, "math", "floor", "floor(number) -> int", "Round down to an integer.\n  floor(2.7)  # 2", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::Int(a.num(0)?.floor() as i64))
    });
    reg!(v, "math", "ceil", "ceil(number) -> int", "Round up to an integer.\n  ceil(2.1)  # 3", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::Int(a.num(0)?.ceil() as i64))
    });
    reg!(v, "math", "round", "round(number, digits?) -> number",
        "Round to the nearest integer, or to a number of decimal digits (then the result is a float).\n  round(2.5)       # 3\n  round(3.14159, 2)  # 3.14",
        |_it, a| {
            a.arity(1, 2)?;
            let x = a.num(0)?;
            match a.opt_int(1)? {
                None | Some(0) => Ok(Value::Int(x.round() as i64)),
                Some(d) => {
                    let m = 10f64.powi(d as i32);
                    Ok(Value::Float((x * m).round() / m))
                }
            }
        });
    reg!(v, "math", "sqrt", "sqrt(number) -> float", "Square root.", |_it, a| {
        a.arity(1, 1)?;
        let x = a.num(0)?;
        if x < 0.0 {
            return a.fail("cannot take the square root of a negative number");
        }
        Ok(Value::Float(x.sqrt()))
    });
    reg!(v, "math", "log", "log(number, base?) -> float", "Logarithm: natural by default, or in the given base.\n  log(1024, 2)  # 10.0", |_it, a| {
        a.arity(1, 2)?;
        let x = a.num(0)?;
        if x <= 0.0 {
            return a.fail("the argument must be positive");
        }
        Ok(Value::Float(match a.opt_num(1)? {
            Some(b) => x.ln() / b.ln(),
            None => x.ln(),
        }))
    });
    reg!(v, "math", "random", "random() -> float", "A random float in [0, 1). Not for cryptographic use.", |it, a| {
        a.arity(0, 0)?;
        Ok(Value::Float((next_rand(it) >> 11) as f64 / (1u64 << 53) as f64))
    });
    reg!(v, "math", "random_int", "random_int(low, high) -> int", "A random integer between low and high, inclusive.\n  random_int(1, 6)", |it, a| {
        a.arity(2, 2)?;
        let (lo, hi) = (a.int(0)?, a.int(1)?);
        if hi < lo {
            return a.fail("high must not be less than low");
        }
        let span = (hi as i128 - lo as i128 + 1) as u128;
        Ok(Value::Int((lo as i128 + (next_rand(it) as u128 % span) as i128) as i64))
    });
    reg!(v, "math", "shuffle", "shuffle(list) -> list", "A randomly reordered copy of a list.", |it, a| {
        a.arity(1, 1)?;
        let mut items = a.items(0)?;
        for i in (1..items.len()).rev() {
            let j = (next_rand(it) % (i as u64 + 1)) as usize;
            items.swap(i, j);
        }
        Ok(Value::list(items))
    });
    reg!(v, "math", "choice", "choice(list) -> value", "A random item from a list. Fails on an empty list.", |it, a| {
        a.arity(1, 1)?;
        let items = a.items(0)?;
        if items.is_empty() {
            return a.fail("the list is empty");
        }
        Ok(items[(next_rand(it) % items.len() as u64) as usize].clone())
    });
}
