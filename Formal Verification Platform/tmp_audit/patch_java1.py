import io, sys

def patch(p, pairs):
    with io.open(p, encoding='utf-8', newline='') as f:
        b = f.read()
    crlf = '\r\n' in b
    s = b.replace('\r\n', '\n')
    for old, new in pairs:
        if s.count(old) != 1:
            print('FAIL %s count=%d %r' % (p, s.count(old), old[:70])); sys.exit(1)
        s = s.replace(old, new)
    if crlf:
        s = s.replace('\n', '\r\n')
    with io.open(p, 'w', encoding='utf-8', newline='') as f:
        f.write(s)
    print('patched', p)

# --- 1) Env: alias map local -> field key -------------------------------------
patch('src/java/lower.rs', [
    (
        "    pub length_rel_assumptions: Vec<(String, VirExpr, Vec<String>)>, // (arr_name, expr, vars)",
        "    pub length_rel_assumptions: Vec<(String, VirExpr, Vec<String>)>, // (arr_name, expr, vars)\n"
        "    // Local name -> field key, for `this.n = n` style copies: a fact stated about\n"
        "    // the parameter (`data = new int[n]`) still holds about the field afterwards.\n"
        "    pub field_aliases: HashMap<String, String>,",
    ),
    (
        "            length_rel_assumptions: Vec::new(),",
        "            length_rel_assumptions: Vec::new(),\n            field_aliases: HashMap::new(),",
    ),
])

# --- 2) record_array_len_relation: allow length-only relations, apply aliases --
OLD_REL = '''fn record_array_len_relation(arr_name: &str, dim_expr: &Expr, env: &mut Env) {
    let mut vars = HashMap::new();
    let mut arrs = Vec::new();
    if let Some(dim_vir) = java_int_expr_to_vir(dim_expr, env, &mut vars, &mut arrs) {
        if !vars.is_empty() {
            let eq = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(VirExpr::Var(len_smt_var(arr_name))),
                Box::new(dim_vir),
            );
            let var_names: Vec<String> = vars.into_values().collect();
            env.length_rel_assumptions
                .push((arr_name.to_string(), eq, var_names));
        }
    }
}
'''

NEW_REL = '''fn record_array_len_relation(arr_name: &str, dim_expr: &Expr, env: &mut Env) {
    let mut vars = HashMap::new();
    let mut arrs = Vec::new();
    if let Some(dim_vir) = java_int_expr_to_vir(dim_expr, env, &mut vars, &mut arrs) {
        // A dimension may be an integer variable (`new int[n]`) or another
        // array's length (`new int[src.length]`); both are facts worth keeping.
        if !vars.is_empty() || !arrs.is_empty() {
            let mut rewriting: HashMap<String, String> = HashMap::new();
            let mut var_names: Vec<String> = Vec::new();
            for (smt_name, orig) in &vars {
                if let Some(field) = env.field_aliases.get(orig) {
                    rewriting.insert(smt_name.clone(), smt_safe_ident(field));
                    var_names.push(field.clone());
                } else {
                    var_names.push(orig.clone());
                }
            }
            let dim_vir = substitute_smt_vars(&dim_vir, &rewriting);
            let eq = VirExpr::Binary(
                VirBinaryOp::Eq,
                Box::new(VirExpr::Var(len_smt_var(arr_name))),
                Box::new(dim_vir),
            );
            env.length_rel_assumptions
                .push((arr_name.to_string(), eq, var_names));
        }
    }
}

/// Rename solver variables inside an already lowered expression.
fn substitute_smt_vars(expr: &VirExpr, map: &HashMap<String, String>) -> VirExpr {
    match expr {
        VirExpr::Var(name) => VirExpr::Var(map.get(name).cloned().unwrap_or_else(|| name.clone())),
        VirExpr::Binary(op, left, right) => VirExpr::Binary(
            *op,
            Box::new(substitute_smt_vars(left, map)),
            Box::new(substitute_smt_vars(right, map)),
        ),
        VirExpr::Unary(op, inner) => VirExpr::Unary(*op, Box::new(substitute_smt_vars(inner, map))),
        VirExpr::Ite(cond, then_expr, else_expr) => VirExpr::Ite(
            Box::new(substitute_smt_vars(cond, map)),
            Box::new(substitute_smt_vars(then_expr, map)),
            Box::new(substitute_smt_vars(else_expr, map)),
        ),
        other => other.clone(),
    }
}
'''
patch('src/java/lower.rs', [(OLD_REL, NEW_REL)])

# --- 3) assignment: maintain the alias map ------------------------------------
OLD_ASSIGN = '''                    match op {
                        AssignOp::Assign => {
                            invalidate_numeric_var(&key, env);'''
NEW_ASSIGN = '''                    match op {
                        AssignOp::Assign => {
                            // `this.n = n` links the parameter to the field for the rest of
                            // the body; any other write to either side breaks the link, so a
                            // length relation is never restated about a value nobody set.
                            env.field_aliases.remove(&key);
                            if key.starts_with("this.") {
                                env.field_aliases.retain(|_, field| field != &key);
                                if let Expr::Ident(_, _) = &**value {
                                    if let Some(rhs_key) = expr_path_key(value, env) {
                                        if !rhs_key.contains('.') {
                                            env.field_aliases.insert(rhs_key, key.clone());
                                        }
                                    }
                                }
                            }
                            invalidate_numeric_var(&key, env);'''
patch('src/java/lower.rs', [(OLD_ASSIGN, NEW_ASSIGN)])
