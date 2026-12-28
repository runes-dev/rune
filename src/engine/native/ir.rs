use super::*;

/// Formate un littéral flottant Python pour LLVM IR. LLVM exige une virgule
/// décimale dans les constantes `double` (par exemple `2.0`, pas `2`).
pub fn float_literal(value: f64) -> String {
    let s = value.to_string();
    if s.contains('.')
        || s.contains('e')
        || s.contains('E')
        || s == "inf"
        || s == "-inf"
        || s == "nan"
    {
        s
    } else {
        format!("{s}.0")
    }
}

pub fn symbol(name: &str) -> String {
    format!("rune_{}", sanitize(name))
}

/// Binds a loop item, unpacking a nested list for a multi-target loop.
pub fn bind_targets(lines: &mut Vec<String>, scope: &mut Env, target: &str, value: &str) {
    let targets: Vec<&str> = target
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    if targets.len() <= 1 {
        scope.insert(target.trim().to_string(), CgValue::Int(format!("%{value}")));
        return;
    }
    let item = format!("item{value}");
    lines.push(format!("%{item} = inttoptr i64 %{value} to ptr"));
    for (index, name) in targets.iter().enumerate() {
        let slot = format!("slot{value}_{index}");
        lines.push(format!(
            "%{slot} = getelementptr inbounds i64, ptr %{item}, i64 {}",
            index + 1
        ));
        let part = format!("part{value}_{index}");
        lines.push(format!("%{part} = load i64, ptr %{slot}"));
        scope.insert(name.to_string(), CgValue::Int(format!("%{part}")));
    }
}

/// A method as a plain function whose first parameter is the instance.
pub fn synthetic_method(class: &Class, method: &Function) -> Function {
    let mut instance_parameters = method.instance_parameters.clone();
    if let Some(first) = method.parameters.first() {
        instance_parameters.push((first.clone(), class.name.clone()));
    }
    // Every instance parameter (e.g. `self`) must also appear as a regular
    // parameter so it is bound in the callee's environment.
    let mut parameters = method.parameters.clone();
    for (name, _) in &method.instance_parameters {
        if !parameters.contains(name) {
            parameters.push(name.clone());
        }
    }
    Function {
        name: format!("{}_{}", class.name, method.name),
        parameters,
        defaults: method.defaults.clone(),
        keyword_only: method.keyword_only.clone(),
        vararg: method.vararg.clone(),
        kwarg: method.kwarg.clone(),
        string_parameters: method.string_parameters.clone(),
        list_parameters: method.list_parameters.clone(),
        instance_parameters,
        body: method.body.clone(),
    }
}

pub fn class_info(class: &Class) -> ClassInfo {
    let Some(init) = class
        .methods
        .iter()
        .find(|method| method.name == "__init__")
    else {
        return ClassInfo::default();
    };
    let mut fields: Vec<FieldInfo> = Vec::new();
    for statement in &init.body {
        let Stmt::SetAttribute {
            object,
            name,
            value,
        } = statement
        else {
            continue;
        };
        if object != "self" || fields.iter().any(|field| field.name == *name) {
            continue;
        }
        let is_string =
            matches!(value, Expr::Name(parameter) if init.string_parameters.contains(parameter));
        let instance = match value {
            Expr::Name(parameter) => init
                .instance_parameters
                .iter()
                .find(|(name, _)| name == parameter)
                .map(|(_, class)| class.clone()),
            _ => None,
        };
        fields.push(FieldInfo {
            name: name.clone(),
            is_string,
            instance,
        });
    }
    ClassInfo { fields }
}

pub fn pointer_return(function: &Function) -> Option<PointerReturn> {
    pub fn scan(body: &[Stmt], kind: &mut Option<PointerReturn>) {
        for statement in body {
            match statement {
                Stmt::Return(Expr::Element(_) | Expr::FString(_) | Expr::String(_)) => {
                    *kind = Some(PointerReturn::Text);
                }
                Stmt::Return(Expr::List(_)) => {
                    if kind.is_none() {
                        *kind = Some(PointerReturn::List);
                    }
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    scan(then_body, kind);
                    scan(else_body, kind);
                }
                _ => {}
            }
        }
    }
    let mut kind = None;
    scan(&function.body, &mut kind);
    kind
}

pub fn sanitize(name: &str) -> String {
    name.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect()
}
