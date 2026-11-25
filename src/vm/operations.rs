use super::*;

impl Vm {
    pub(super) fn unary_value(&self, op: &str, value: Value) -> Result<Value> {
        if matches!(self.heap.get(value), Some(Object::Function(_))) && op != "not" {
            return Err(ValueError::new("error_function_in_operator"));
        }
        Ok(match op {
            "+" => {
                value
                    .number()
                    .ok_or_else(|| ValueError::new("error_bad_unary_operator"))?;
                value
            }
            "-" => Value::Number(
                -value
                    .number()
                    .ok_or_else(|| ValueError::new("error_bad_unary_operator"))?,
            ),
            "not" => Value::Bool(!self.heap.truth_with(value, self.error_forgot_call)?),
            _ => return Err(ValueError::new("unsupported_unary_operator")),
        })
    }
    fn function_operator(&self, left: Value, right: Value, op: &str) -> Result<()> {
        if (matches!(self.heap.get(left), Some(Object::Function(_)))
            || matches!(self.heap.get(right), Some(Object::Function(_))))
            && ((!matches!(op, "and" | "or" | "." | "==" | "!=" | "in" | "not in"))
                || (self.error_forgot_call && matches!(op, "==" | "!=" | "in" | "not in")))
        {
            return Err(ValueError::new("error_function_in_operator"));
        }
        Ok(())
    }
    pub(super) fn pair(
        &self,
        left: Value,
        right: Value,
        op: &str,
        steps: &mut i32,
        host: &impl Host,
        chain: bool,
    ) -> Result<bool> {
        self.function_operator(left, right, op)?;
        Ok(match op {
            "==" => self.heap.py_equals(left, right, steps)?,
            "!=" => !self.heap.py_equals(left, right, steps)?,
            ">=" => self.heap.compare_with(left, right, steps, host)? >= 0,
            "<=" => self.heap.compare_with(left, right, steps, host)? <= 0,
            ">" => self.heap.compare_with(left, right, steps, host)? > 0,
            "<" => self.heap.compare_with(left, right, steps, host)? < 0,
            "in" | "not in" => {
                let found =
                    if matches!(self.heap.get(right), Some(Object::Dict(_) | Object::Set(_))) {
                        let mut ignored = -1;
                        let found = self.heap.contains(right, left, &mut ignored)?;
                        let cost = self.heap.size(left)?;
                        if chain {
                            *steps = steps.wrapping_add(cost);
                        } else {
                            *steps = cost;
                        }
                        found
                    } else {
                        self.heap.contains(right, left, steps)?
                    };
                if op == "not in" { !found } else { found }
            }
            _ => {
                if left.number().is_none() || right.number().is_none() {
                    return Err(ValueError::new("error_bad_bin_operator"));
                }
                true
            }
        })
    }
    pub(super) fn binary_value(
        &mut self,
        left: Value,
        right: Value,
        op: &str,
        host: &impl Host,
    ) -> Result<value::Costed> {
        self.function_operator(left, right, op)?;
        if op == "+" && (left.number().is_none() || right.number().is_none()) {
            return self.heap.concat(left, right);
        }
        if op == "[]" {
            let indices = self.sequence(right)?;
            let mut steps = 0;
            let value = self.heap.index(left, &indices, &mut steps, None)?;
            return Ok(value::Costed { value, steps });
        }
        if matches!(op, "==" | "!=" | ">=" | "<=" | ">" | "<" | "in" | "not in") {
            let mut steps = 0;
            let value = Value::Bool(self.pair(left, right, op, &mut steps, host, false)?);
            return Ok(value::Costed { value, steps });
        }
        if matches!(op, "and" | "or") {
            return Ok(value::Costed {
                value: right,
                steps: 1,
            });
        }
        if op == "." {
            let Some(Object::Function(function)) = self.heap.get(right) else {
                return Err(ValueError::new("error_unknown_method"));
            };
            let mut function = function.clone();
            function.method_object = Some(left);
            return Ok(value::Costed {
                value: self.heap.function(function),
                steps: 0,
            });
        }
        if right.number() == Some(0.0) && matches!(op, "/" | "//" | "%") {
            return Err(ValueError::new("error_division_by_zero"));
        }
        let lhs = left
            .number()
            .ok_or_else(|| ValueError::new("error_bad_bin_operator"))?;
        let rhs = right
            .number()
            .ok_or_else(|| ValueError::new("error_bad_bin_operator"))?;
        let value = match op {
            "+" => lhs + rhs,
            "-" => lhs - rhs,
            "*" => lhs * rhs,
            "/" => lhs / rhs,
            "//" => crate::script::floor_division(lhs, rhs),
            "%" => crate::script::modulo(lhs, rhs),
            "**" => host.pow(lhs, rhs)?,
            _ => return Err(ValueError::new("unsupported_binary_operator")),
        };
        Ok(value::Costed {
            value: Value::Number(value),
            steps: 1,
        })
    }
    pub(super) fn assigned_value(
        &mut self,
        before: Option<Value>,
        rhs: Value,
        op: &str,
    ) -> Result<value::Costed> {
        if op == "=" {
            return Ok(value::Costed {
                value: rhs,
                steps: 0,
            });
        }
        let before =
            before.ok_or_else(|| ValueError::new("error_arith_assign_not_used_on_number"))?;
        if op == "+=" {
            return self.heap.inplace_add(before, rhs);
        }
        let left = before
            .number()
            .ok_or_else(|| ValueError::new("error_arith_assign_not_used_on_number"))?;
        let right = rhs
            .number()
            .ok_or_else(|| ValueError::new("error_arith_assign_not_used_on_number"))?;
        // The original assignment helper checks '/' and '//' rather than '/='
        // and '//='. Its augmented forms therefore retain IEEE zero division.
        let value = match op {
            "-=" => left - right,
            "*=" => left * right,
            "/=" => left / right,
            "//=" => crate::script::floor_division(left, right),
            "%=" => crate::script::modulo(left, right),
            _ => return Err(ValueError::new("unsupported_assignment_operator")),
        };
        Ok(value::Costed {
            value: Value::Number(value),
            steps: 1,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unary_minus_preserves_native_sign_bits() {
        let vm = Vm::new(Default::default(), Default::default());
        for bits in [0, 1, 0x7ff8_0000_0000_1234, 0x8000_0000_0000_0000] {
            let value = vm
                .unary_value("-", Value::Number(f64::from_bits(bits)))
                .unwrap();
            assert_eq!(value.number().unwrap().to_bits(), bits ^ (1 << 63));
        }
    }
}
