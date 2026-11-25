use super::*;

struct ScopeMap {
    stores: HashMap<u32, StoreId>,
}
impl ScopeRoots for ScopeMap {
    fn scope_stores(&mut self, scope: u32) -> Result<Vec<StoreId>> {
        Ok(vec![
            *self
                .stores
                .get(&scope)
                .ok_or_else(|| ValueError::new("unknown_scope"))?,
        ])
    }
}
impl ScopeCloner for ScopeMap {
    fn copy_scope(&mut self, scope: u32, heap: &mut Heap, copies: &mut CloneMap) -> Result<u32> {
        if let Some(scope) = copies.scopes.get(&scope) {
            return Ok(*scope);
        }
        let source = *self
            .stores
            .get(&scope)
            .ok_or_else(|| ValueError::new("unknown_scope"))?;
        let target = scope + 100;
        copies.scopes.insert(scope, target);
        let fields = heap.copy_store_with(source, copies, self)?;
        self.stores.insert(target, fields);
        Ok(target)
    }
}

#[test]
fn collection_traces_closures_receivers_stores_and_cycles_before_reusing_slots() {
    let mut heap = Heap::new();
    let cycle = heap.list(vec![]);
    heap.append(cycle, cycle).unwrap();
    let global = heap.new_store();
    heap.store_set(global, "cycle".into(), cycle, false);
    let receiver = heap.string("retained receiver");
    let function = heap.function(Function {
        name: "f".into(),
        implementation: Implementation::Script { module: 0, node: 1 },
        lexical_scope: Some(5),
        method_object: Some(receiver),
        is_free: false,
    });
    let dead = heap.list(vec![]);
    heap.append(dead, dead).unwrap();
    let dead_store = heap.new_store();
    heap.store_set(dead_store, "unreachable".into(), dead, false);
    let mut scopes = ScopeMap {
        stores: HashMap::from([(5, global)]),
    };
    let collection = heap.collect_with(&[function], &[], &mut scopes).unwrap();
    assert_eq!(collection.objects_freed, 1);
    assert!(collection.stores_freed.contains(&dead_store));
    assert!(heap.get(cycle).is_some());
    assert!(heap.get(receiver).is_some());
    assert!(heap.get(function).is_some());
    assert!(heap.get(dead).is_none());
    let replacement = heap.string("reused");
    assert_eq!(replacement, dead);
    assert_eq!(heap.store_get(global, "cycle"), Some((cycle, false)));
}

#[test]
fn missing_scope_root_hook_never_sweeps_partially_marked_heap() {
    let mut heap = Heap::new();
    let dead = heap.string("not a root");
    let function = heap.function(Function {
        name: "f".into(),
        implementation: Implementation::Script { module: 0, node: 0 },
        lexical_scope: Some(1),
        method_object: None,
        is_free: false,
    });
    assert_eq!(
        heap.collect(&[function], &[]).unwrap_err().key,
        "unsupported_scope_roots"
    );
    assert!(heap.get(dead).is_some());
    assert!(heap.get(function).is_some());
}

#[test]
fn closure_copy_registers_targets_before_following_recursive_scope_graph() {
    let mut heap = Heap::new();
    let store = heap.new_store();
    let shared = heap.list(vec![Value::Number(7.0)]);
    let function = heap.function(Function {
        name: "recur".into(),
        implementation: Implementation::Script { module: 0, node: 2 },
        lexical_scope: Some(3),
        method_object: Some(shared),
        is_free: false,
    });
    heap.store_set(store, "function".into(), function, true);
    heap.store_set(store, "list".into(), shared, false);
    let mut scopes = ScopeMap {
        stores: HashMap::from([(3, store)]),
    };
    let mut copies = CloneMap::default();
    let cloned = heap
        .deep_copy_with(function, &mut copies, &mut scopes)
        .unwrap();
    let Object::Function(copied) = heap.get(cloned).unwrap() else {
        panic!()
    };
    let copied = copied.clone();
    let copied_store = scopes.stores[&copied.lexical_scope.unwrap()];
    assert_ne!(cloned, function);
    assert_ne!(copied_store, store);
    assert_eq!(
        heap.store_get(copied_store, "function"),
        Some((cloned, true))
    );
    let cloned_list = heap.store_get(copied_store, "list").unwrap().0;
    assert_eq!(copied.method_object, Some(cloned_list));
    assert_ne!(cloned_list, shared);
    heap.append(shared, Value::Number(9.0)).unwrap();
    assert_eq!(heap.count(cloned_list).unwrap(), 1);
}

#[test]
fn failed_clone_retains_original_partial_copy_map_shape() {
    let mut heap = Heap::new();
    let source = heap.list(vec![Value::Number(1.0), Value::Null]);
    let mut copies = CloneMap::default();
    assert_eq!(
        heap.deep_copy(source, &mut copies).unwrap_err().key,
        "NullReferenceException"
    );
    let partial = heap.deep_copy(source, &mut copies).unwrap();
    assert_eq!(heap.graph_shape(partial).unwrap(), "L0[N3FF0000000000000]");
}

#[test]
fn two_module_wrappers_sharing_one_store_clone_to_one_wrapper() {
    let mut heap = Heap::new();
    let store = heap.new_store();
    let first = heap.module(Module {
        name: "a".into(),
        fields: store,
        fully_initialized: true,
    });
    let second = heap.module(Module {
        name: "b".into(),
        fields: store,
        fully_initialized: false,
    });
    let mut copies = CloneMap::default();
    let a = heap.deep_copy(first, &mut copies).unwrap();
    let b = heap.deep_copy(second, &mut copies).unwrap();
    assert_eq!(a, b);
    assert!(
        matches!(heap.get(a),Some(Object::Module(module))if module.fully_initialized&&module.name=="a")
    );
}

#[test]
fn iterator_source_is_sufficient_to_root_the_container() {
    let mut heap = Heap::new();
    let list = heap.list(vec![Value::Number(1.0)]);
    let mut iterator = heap.iterator(list).unwrap();
    heap.collect(&[iterator.source()], &[]).unwrap();
    assert_eq!(heap.next(&mut iterator).unwrap(), Some(Value::Number(1.0)));
}
#[test]
fn ground_name_hash_and_managed_identity_tuple_hash_are_distinct() {
    // Original Core/Utils/Unity probe: 32 distinct GroundSO wrappers sharing one
    // objectName collapse as direct keys, but remain 32 tuple and nested keys.
    let mut heap = Heap::new();
    let first = Value::ground(7, 0, "mushroom");
    let first_tuple = heap.tuple(vec![first]);
    let first_nested = heap.tuple(vec![first_tuple]);
    let direct = heap.dict();
    let tuples = heap.dict();
    let nested = heap.dict();
    let direct_set = heap.set();
    let tuple_set = heap.set();
    heap.dict_insert(direct, first, Value::Number(1.)).unwrap();
    heap.dict_insert(tuples, first_tuple, Value::Number(1.))
        .unwrap();
    heap.dict_insert(nested, first_nested, Value::Number(1.))
        .unwrap();
    for variant in 0..32 {
        let ground = Value::ground(7, variant, "mushroom");
        let tuple = heap.tuple(vec![ground]);
        let outer = heap.tuple(vec![tuple]);
        let mut steps = 0;
        assert!(heap.py_equals(first, ground, &mut steps).unwrap());
        assert_eq!(heap.hash(first).unwrap(), heap.hash(ground).unwrap());
        assert!(heap.dict_get(direct, ground).unwrap().is_some());
        assert_eq!(
            heap.dict_get(tuples, tuple).unwrap().is_some(),
            variant == 0
        );
        assert_eq!(
            heap.dict_get(nested, outer).unwrap().is_some(),
            variant == 0
        );
        heap.set_insert(direct_set, ground).unwrap();
        heap.set_insert(tuple_set, tuple).unwrap();
        let copied = heap.deep_copy(ground, &mut CloneMap::default()).unwrap();
        assert_eq!(copied, ground);
        let repeat = heap.tuple(vec![copied]);
        assert_eq!(heap.hash(tuple).unwrap(), heap.hash(repeat).unwrap());
    }
    assert_eq!(heap.count(direct_set).unwrap(), 1);
    assert_eq!(heap.count(tuple_set).unwrap(), 32);
    assert_eq!(std::mem::size_of::<Value>(), 16);
}
