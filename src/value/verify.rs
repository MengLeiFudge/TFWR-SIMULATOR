use super::*;
use crate::verify::Verification;
use std::{collections::BTreeMap, io::BufRead};

fn number<T: std::str::FromStr>(text: &str) -> std::result::Result<T, String> {
    text.parse().map_err(|_| format!("invalid number {text}"))
}
fn bits(text: &str) -> std::result::Result<f64, String> {
    u64::from_str_radix(text, 16)
        .map(f64::from_bits)
        .map_err(|e| e.to_string())
}
fn units(text: &str) -> std::result::Result<Vec<u16>, String> {
    if text == "-" {
        return Ok(vec![]);
    }
    if !text.len().is_multiple_of(4) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid UTF16 text".into());
    }
    (0..text.len())
        .step_by(4)
        .map(|index| u16::from_str_radix(&text[index..index + 4], 16).map_err(|e| e.to_string()))
        .collect()
}
fn string(text: &str) -> std::result::Result<String, String> {
    String::from_utf16(&units(text)?).map_err(|e| e.to_string())
}
fn references(text: &str, values: &[Value]) -> std::result::Result<Vec<Value>, String> {
    if text == "-" {
        return Ok(vec![]);
    }
    text.split(',')
        .map(|index| {
            number::<usize>(index).and_then(|index| {
                values
                    .get(index)
                    .copied()
                    .ok_or("invalid value reference".into())
            })
        })
        .collect()
}
fn value(text: &str, values: &[Value]) -> std::result::Result<Value, String> {
    values
        .get(number::<usize>(text)?)
        .copied()
        .ok_or("invalid value reference".into())
}
fn save(id: &str, new_value: Value, values: &mut Vec<Value>) -> std::result::Result<(), String> {
    if number::<usize>(id)? != values.len() {
        return Err("value label sequence mismatch".into());
    }
    values.push(new_value);
    Ok(())
}
fn error<T>(actual: &Result<T>, expected: &str) -> std::result::Result<(), String> {
    let key = actual.as_ref().err().map_or("", |error| error.key);
    if key != string(expected)? {
        return Err(format!(
            "expected error {:?}, got {key:?}",
            string(expected)?
        ));
    }
    Ok(())
}
fn equal<T: std::fmt::Debug + PartialEq>(
    actual: T,
    expected: T,
) -> std::result::Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("expected {expected:?}, got {actual:?}"))
    }
}

pub fn verify(reader: impl BufRead) -> std::result::Result<Verification, String> {
    let mut lines = reader.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some("tfwr-values-v1")
    {
        return Err("missing tfwr-values-v1 header".into());
    }
    let mut result = Verification {
        assertions: 0,
        categories: BTreeMap::new(),
    };
    let mut heap = Heap::new();
    let mut values = vec![];
    let mut copies: HashMap<i32, CloneMap> = HashMap::new();
    let mut iterators: HashMap<i32, ValueIterator> = HashMap::new();
    let mut ended = false;
    let mut rows = 0;
    for (index, line) in lines.enumerate() {
        if ended {
            return Err("data after footer".into());
        }
        let line = line.map_err(|e| e.to_string())?;
        let fields: Vec<_> = line.split_whitespace().collect();
        let check = (|| -> std::result::Result<Option<&str>, String> {
            match fields.as_slice() {
                ["value", id, kind, args @ ..] => {
                    let new_value = match (*kind, args) {
                        ("number", [digits]) => Value::Number(bits(digits)?),
                        ("bool", [digits]) => Value::Bool(number::<u8>(digits)? != 0),
                        ("null", []) => Value::Null,
                        ("none", []) => Value::None,
                        ("unassigned", []) => Value::Unassigned,
                        ("string", [text]) => heap.text(units(text)?),
                        ("list", [ids]) => heap.list(references(ids, &values)?),
                        ("tuple", [ids]) => heap.tuple(references(ids, &values)?),
                        ("sequence", [ids]) => {
                            heap.alloc(Object::Sequence(references(ids, &values)?))
                        }
                        ("range", [start, end, step]) => heap
                            .range(bits(start)?, bits(end)?, bits(step)?)
                            .map_err(|e| e.key.to_string())?,
                        ("dict", []) => heap.dict(),
                        ("set", []) => heap.set(),
                        ("direction", [direction]) => Value::Direction(number(direction)?),
                        ("drone", [drone, generation]) => heap.alloc(Object::Drone(DroneHandle {
                            id: number(drone)?,
                            generation: number(generation)?,
                            return_value: None,
                        })),
                        ("function", [name]) => heap.function(Function {
                            name: (*name).into(),
                            implementation: Implementation::Builtin { index: u16::MAX },
                            lexical_scope: None,
                            method_object: None,
                            is_free: false,
                        }),
                        ("module", [name]) => {
                            let fields = heap.new_store();
                            heap.module(Module {
                                name: (*name).into(),
                                fields,
                                fully_initialized: false,
                            })
                        }
                        ("module_alias", [source, name]) => {
                            let Some(Object::Module(module)) = heap.get(value(source, &values)?)
                            else {
                                return Err("module alias source is not module".into());
                            };
                            let fields = module.fields;
                            heap.module(Module {
                                name: (*name).into(),
                                fields,
                                fully_initialized: false,
                            })
                        }
                        ("bag", [name, ids]) => {
                            let fields = heap.new_store();
                            for (index, value) in references(ids, &values)?.into_iter().enumerate()
                            {
                                heap.store_set(
                                    fields,
                                    ((b'a' + index as u8) as char).to_string(),
                                    value,
                                    true,
                                );
                            }
                            heap.alloc(Object::Bag {
                                name: (*name).into(),
                                fields,
                                hidden: None,
                            })
                        }
                        ("boundfunction", [name, receiver]) => heap.function(Function {
                            name: (*name).into(),
                            implementation: Implementation::Builtin { index: u16::MAX },
                            lexical_scope: None,
                            method_object: Some(value(receiver, &values)?),
                            is_free: false,
                        }),
                        _ => return Err("invalid value construction".into()),
                    };
                    save(id, new_value, &mut values)?;
                    Ok(None)
                }
                ["eq", left, right, initial, expected, end, expected_error] => {
                    let mut steps = number(initial)?;
                    let actual =
                        heap.py_equals(value(left, &values)?, value(right, &values)?, &mut steps);
                    error(&actual, expected_error)?;
                    equal(actual.unwrap_or(false), number::<u8>(expected)? != 0)?;
                    equal(steps, number(end)?)?;
                    Ok(Some("value_equality"))
                }
                ["hash", input, expected, expected_error] => {
                    let actual = heap.hash(value(input, &values)?);
                    error(&actual, expected_error)?;
                    equal(actual.unwrap_or(0), number(expected)?)?;
                    Ok(Some("value_hash"))
                }
                ["size", input, expected, expected_error] => {
                    let actual = heap.size(value(input, &values)?);
                    error(&actual, expected_error)?;
                    equal(actual.unwrap_or(0), number(expected)?)?;
                    Ok(Some("value_size"))
                }
                ["truth", input, expected, expected_error] => {
                    let actual = heap.truth(value(input, &values)?);
                    error(&actual, expected_error)?;
                    equal(actual.unwrap_or(false), number::<u8>(expected)? != 0)?;
                    Ok(Some("value_truth"))
                }
                [
                    "contains",
                    container,
                    item,
                    initial,
                    expected,
                    end,
                    expected_error,
                ] => {
                    let mut steps = number(initial)?;
                    let actual = heap.contains(
                        value(container, &values)?,
                        value(item, &values)?,
                        &mut steps,
                    );
                    error(&actual, expected_error)?;
                    equal(actual.unwrap_or(false), number::<u8>(expected)? != 0)?;
                    equal(steps, number(end)?)?;
                    Ok(Some("value_contains"))
                }
                [
                    "at",
                    output,
                    container,
                    indices,
                    set,
                    initial,
                    end,
                    expected_error,
                ] => {
                    let mut steps = number(initial)?;
                    let set = if *set == "-1" {
                        None
                    } else {
                        Some(value(set, &values)?)
                    };
                    let actual = heap.index(
                        value(container, &values)?,
                        &references(indices, &values)?,
                        &mut steps,
                        set,
                    );
                    error(&actual, expected_error)?;
                    equal(steps, number(end)?)?;
                    if let Ok(actual) = actual {
                        save(output, actual, &mut values)?;
                    } else if *output != "-1" {
                        return Err("error result has a value label".into());
                    }
                    Ok(Some("value_index"))
                }
                ["call", output, name, args, cost, expected_error] => {
                    let arguments = references(args, &values)?;
                    let actual = match (*name, arguments.as_slice()) {
                        ("Append", [list, item]) => heap.append(*list, *item),
                        ("Add", [set, item]) => heap.add(*set, *item),
                        ("Remove", [container, item]) => heap.remove(*container, *item),
                        ("Pop", [container]) => heap.pop(*container, None),
                        ("Pop", [container, item]) => heap.pop(*container, Some(*item)),
                        ("Insert", [container, index, item]) => heap.insert(
                            *container,
                            index.number().ok_or("invalid number argument")?,
                            *item,
                        ),
                        ("ListConstructor", []) => heap.list_constructor(None),
                        ("ListConstructor", [input]) => heap.list_constructor(Some(*input)),
                        ("SetConstructor", []) => heap.set_constructor(None),
                        ("SetConstructor", [input]) => heap.set_constructor(Some(*input)),
                        ("DictConstructor", []) => heap.dict_constructor(None),
                        ("DictConstructor", [input]) => heap.dict_constructor(Some(*input)),
                        _ => return Err("unsupported builtin corpus call".into()),
                    };
                    error(&actual, expected_error)?;
                    equal(
                        actual
                            .as_ref()
                            .map_or(0.0, |result| f64::from(result.steps))
                            .to_bits(),
                        bits(cost)?.to_bits(),
                    )?;
                    if let Ok(actual) = actual {
                        save(output, actual.value, &mut values)?;
                    } else if *output != "-1" {
                        return Err("failed call has value label".into());
                    }
                    Ok(Some("value_builtin"))
                }
                ["clone", output, source, map, expected_error] => {
                    let actual = heap.deep_copy(
                        value(source, &values)?,
                        copies.entry(number(map)?).or_default(),
                    );
                    error(&actual, expected_error)?;
                    if let Ok(actual) = actual {
                        save(output, actual, &mut values)?;
                    } else if *output != "-1" {
                        return Err("failed clone has value label".into());
                    }
                    Ok(Some("value_clone"))
                }
                ["iter", id, source] => {
                    iterators.insert(
                        number(id)?,
                        heap.iterator(value(source, &values)?)
                            .map_err(|e| e.key.to_string())?,
                    );
                    Ok(None)
                }
                ["next", output, id, more, expected_error] => {
                    let iterator = iterators
                        .get_mut(&number::<i32>(id)?)
                        .ok_or("invalid iterator")?;
                    let actual = heap.next(iterator);
                    error(&actual, expected_error)?;
                    equal(
                        actual.as_ref().ok().is_some_and(Option::is_some),
                        number::<u8>(more)? != 0,
                    )?;
                    if let Ok(Some(actual)) = actual {
                        save(output, actual, &mut values)?;
                    } else if *output != "-1" {
                        return Err("missing next has value label".into());
                    }
                    Ok(Some("value_iteration"))
                }
                ["dict_raw", dict, key, input] => {
                    heap.dict_insert(
                        value(dict, &values)?,
                        value(key, &values)?,
                        value(input, &values)?,
                    )
                    .map_err(|e| e.key.to_string())?;
                    Ok(None)
                }
                ["module_set", module, name, input] => {
                    heap.namespace_set(
                        value(module, &values)?,
                        string(name)?,
                        value(input, &values)?,
                    )
                    .map_err(|e| e.key.to_string())?;
                    Ok(None)
                }
                ["lookup", output, source, name, expected_error] => {
                    let actual = heap.namespace_lookup(value(source, &values)?, &string(name)?);
                    error(&actual, expected_error)?;
                    if let Ok((value, _)) = actual {
                        save(output, value, &mut values)?;
                    } else if *output != "-1" {
                        return Err("failed namespace lookup has value label".into());
                    }
                    Ok(Some("value_namespace"))
                }
                ["receiver", output, function] => {
                    let Some(Object::Function(function)) = heap.get(value(function, &values)?)
                    else {
                        return Err("receiver source is not function".into());
                    };
                    save(
                        output,
                        function.method_object.unwrap_or(Value::Null),
                        &mut values,
                    )?;
                    Ok(Some("value_receiver"))
                }
                ["shape", input, expected] => {
                    equal(
                        heap.graph_shape(value(input, &values)?)
                            .map_err(|e| e.key.to_string())?,
                        string(expected)?,
                    )?;
                    Ok(Some("value_graph"))
                }
                ["end", expected] => {
                    equal(rows, number::<usize>(expected)?)?;
                    ended = true;
                    Ok(None)
                }
                _ => Err("unknown operation or incorrect field count".into()),
            }
        })();
        match check {
            Ok(Some(category)) => {
                result.assertions += 1;
                *result.categories.entry(category.into()).or_default() += 1;
            }
            Ok(None) => (),
            Err(error) => return Err(format!("line {} ({line}): {error}", index + 2)),
        }
        if !ended {
            rows += 1;
        }
    }
    if !ended
        || ![
            "value_equality",
            "value_hash",
            "value_size",
            "value_truth",
            "value_contains",
            "value_index",
            "value_builtin",
            "value_clone",
            "value_iteration",
            "value_graph",
        ]
        .iter()
        .all(|category| result.categories.contains_key(*category))
    {
        return Err("incomplete value corpus".into());
    }
    Ok(result)
}
