import io, sys

p = 'src/c/analyzer.rs'
mode = sys.argv[1]
s = io.open(p, encoding='utf-8', newline='').read()
crlf = '\r\n' in s
s = s.replace('\r\n', '\n')

FREE_NULL = """                // `free(NULL)` is a no-op: when the argument is provably NULL the
                // callee frees nothing, so nothing may become freed here.
                let (arg_st, _) = self.eval_ptr_expr(arg, env);
                if matches!(arg, Expr::NullLit(_) | Expr::IntLit(0, _))
                    || env.is_state_definitely_null(&arg_st)
                {
                    self.obligations_total += 1;
                    self.obligations_proved_safe += 1;
                    continue;
                }
"""
MERGE = """                        let a_freed = self.freed_regions.contains(&a);
                        let b_freed = self.freed_regions.contains(&b);
                        if a != b && a_freed != b_freed {
                            *my_v = if a_freed { v.clone() } else { my_v.clone() };
                        } else {
                            *my_v = PtrState::join(my_v, v);
                        }
"""
MERGE_OFF = """                        let _ = a;
                        let _ = b;
                        *my_v = PtrState::join(my_v, v);
"""

if mode == 'no-free-null':
    assert s.count(FREE_NULL) == 1
    s = s.replace(FREE_NULL, '')
elif mode == 'no-merge-rule':
    assert s.count(MERGE) == 1
    s = s.replace(MERGE, MERGE_OFF)
else:
    raise SystemExit('unknown mode ' + mode)

if crlf:
    s = s.replace('\n', '\r\n')
io.open(p, 'w', encoding='utf-8', newline='').write(s)
print('variant applied:', mode)
