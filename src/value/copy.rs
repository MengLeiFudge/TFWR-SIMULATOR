use super::*;
use crate::fxhash::FxHashMap;

#[derive(Default, Debug)]
pub struct CloneMap {
    pub objects: FxHashMap<ObjId, ObjId>,
    pub stores: FxHashMap<StoreId, StoreId>,
    pub scopes: FxHashMap<u32, u32>,
    pub modules: FxHashMap<StoreId, ObjId>,
}
pub trait ScopeCloner {
    fn copy_scope(&mut self, scope: u32, heap: &mut Heap, copies: &mut CloneMap) -> Result<u32>;
    fn copy_implementation(
        &mut self,
        implementation: Implementation,
        _: &mut CloneMap,
    ) -> Result<Implementation> {
        Ok(implementation)
    }
}
pub struct NoScopes;
impl ScopeCloner for NoScopes {
    fn copy_scope(&mut self, scope: u32, _: &mut Heap, copies: &mut CloneMap) -> Result<u32> {
        copies
            .scopes
            .get(&scope)
            .copied()
            .ok_or_else(|| ValueError::new("unsupported_scope_clone"))
    }
}

impl Heap {
    pub fn deep_copy(&mut self, value: Value, copies: &mut CloneMap) -> Result<Value> {
        self.deep_copy_with(value, copies, &mut NoScopes)
    }
    pub fn copy_store_with(
        &mut self,
        store: StoreId,
        copies: &mut CloneMap,
        scopes: &mut impl ScopeCloner,
    ) -> Result<StoreId> {
        if let Some(copy) = copies.stores.get(&store) {
            return Ok(*copy);
        }
        let target = self.new_store();
        copies.stores.insert(store, target);
        let fields = self.store(store).fields.clone();
        for binding in fields {
            let value = self.deep_copy_with(binding.value, copies, scopes)?;
            self.store_set_symbol(target, binding.symbol, value, binding.is_static);
        }
        Ok(target)
    }
    pub fn deep_copy_with(
        &mut self,
        value: Value,
        copies: &mut CloneMap,
        scopes: &mut impl ScopeCloner,
    ) -> Result<Value> {
        if matches!(value, Value::Null) {
            return Err(ValueError::new("NullReferenceException"));
        }
        let Some(id) = value.object() else {
            return Ok(value);
        };
        let object = self.objects[id.0 as usize]
            .as_ref()
            .expect("live value")
            .clone();
        if matches!(
            object,
            Object::Text(_) | Object::Range(_) | Object::Bag { .. } | Object::Drone(_)
        ) {
            return Ok(value);
        }
        if let Some(copy) = copies.objects.get(&id) {
            return Ok(Value::Object(*copy));
        }
        if let Object::Module(module) = &object
            && let Some(copy) = copies.modules.get(&module.fields)
        {
            return Ok(Value::Object(*copy));
        }
        if matches!(object, Object::Sequence(_)) {
            return Err(ValueError::new("NotImplementedException"));
        }
        let target = self.alloc(Object::Sequence(vec![]));
        copies.objects.insert(id, target.object().unwrap());
        let copied = match object {
            Object::List(values) | Object::Tuple(values) => {
                let tuple = matches!(self.get(value), Some(Object::Tuple(_)));
                *self.get_mut(target).unwrap() = if tuple {
                    Object::Tuple(vec![])
                } else {
                    Object::List(vec![])
                };
                for value in values {
                    let copied = self.deep_copy_with(value, copies, scopes)?;
                    match self.get_mut(target).unwrap() {
                        Object::List(elements) | Object::Tuple(elements) => elements.push(copied),
                        _ => unreachable!(),
                    }
                }
                return Ok(target);
            }
            Object::Dict(table) | Object::Set(table) => {
                let set = table.is_set;
                *self.get_mut(target).unwrap() = if set {
                    Object::Set(Table::new(true, 0))
                } else {
                    Object::Dict(Table::new(false, 0))
                };
                for entry in table.entries.into_iter().flatten() {
                    let key = self.deep_copy_with(entry.key, copies, scopes)?;
                    if set {
                        self.set_insert(target, key)?;
                    } else {
                        let value = self.deep_copy_with(entry.value, copies, scopes)?;
                        self.dict_insert(target, key, value)?;
                    }
                }
                return Ok(target);
            }
            Object::Module(module) => {
                copies
                    .modules
                    .insert(module.fields, target.object().unwrap());
                let source = module.fields;
                let existing = copies.stores.get(&source).copied();
                let fields = existing.unwrap_or_else(|| self.new_store());
                copies.stores.insert(source, fields);
                *self.get_mut(target).unwrap() = Object::Module(Module { fields, ..module });
                if existing.is_none() {
                    for binding in self.store(source).fields.clone() {
                        let value = self.deep_copy_with(binding.value, copies, scopes)?;
                        self.store_set_symbol(fields, binding.symbol, value, binding.is_static);
                    }
                }
                return Ok(target);
            }
            Object::Function(mut function) => {
                let mut placeholder = function.clone();
                placeholder.lexical_scope = None;
                *self.get_mut(target).unwrap() = Object::Function(placeholder);
                function.implementation =
                    scopes.copy_implementation(function.implementation, copies)?;
                if let Some(scope) = function.lexical_scope {
                    function.lexical_scope = Some(if let Some(scope) = copies.scopes.get(&scope) {
                        *scope
                    } else {
                        scopes.copy_scope(scope, self, copies)?
                    });
                }
                if let Some(receiver) = function.method_object {
                    function.method_object = Some(self.deep_copy_with(receiver, copies, scopes)?);
                }
                Object::Function(function)
            }
            _ => unreachable!(),
        };
        *self.get_mut(target).unwrap() = copied;
        Ok(target)
    }
}
