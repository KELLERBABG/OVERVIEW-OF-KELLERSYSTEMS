use crate::path_constraints::PathConstraint;
use crate::smt::{SmtModelValue, SmtResult, SmtSolver};
use crate::types::SymbolicValue;
use libloading::Library;
use std::ffi::{c_char, c_uint, c_void, CStr, CString};

type Handle = *mut c_void;
unsafe extern "C" fn ignore_z3_error(_: Handle, _: c_uint) {}

pub(crate) fn solve_native(solver: &SmtSolver, constraint: &PathConstraint) -> SmtResult {
    match native_query(solver, constraint) {
        Ok(result) => result,
        Err(error) => SmtResult::Error(error),
    }
}
fn native_query(solver: &SmtSolver, constraint: &PathConstraint) -> Result<SmtResult, String> {
    let path = std::env::var_os("SYMEX_Z3_LIBRARY").unwrap_or_else(|| {
        if cfg!(target_os = "windows") {
            "libz3.dll".into()
        } else if cfg!(target_os = "macos") {
            "libz3.dylib".into()
        } else {
            "libz3.so".into()
        }
    });
    // The library owns every function pointer and outlives the Z3 context.
    unsafe {
        let library = Library::new(&path).map_err(|e| {
            format!("Z3 unavailable: {e}; set SYMEX_Z3_LIBRARY to the native Z3 library")
        })?;
        macro_rules! symbol {
            ($name:literal, $signature:ty) => {
                *library
                    .get::<$signature>(concat!($name, "\0").as_bytes())
                    .map_err(|e| e.to_string())?
            };
        }
        let mk_config = symbol!("Z3_mk_config", unsafe extern "C" fn() -> Handle);
        let del_config = symbol!("Z3_del_config", unsafe extern "C" fn(Handle));
        let set_param = symbol!(
            "Z3_set_param_value",
            unsafe extern "C" fn(Handle, *const c_char, *const c_char)
        );
        let mk_context = symbol!("Z3_mk_context", unsafe extern "C" fn(Handle) -> Handle);
        let del_context = symbol!("Z3_del_context", unsafe extern "C" fn(Handle));
        let set_handler = symbol!(
            "Z3_set_error_handler",
            unsafe extern "C" fn(Handle, unsafe extern "C" fn(Handle, c_uint))
        );
        let eval = symbol!(
            "Z3_eval_smtlib2_string",
            unsafe extern "C" fn(Handle, *const c_char) -> *const c_char
        );
        let get_error = symbol!("Z3_get_error_code", unsafe extern "C" fn(Handle) -> c_uint);
        let query =
            CString::new(solver.constraint_to_smt_lib(constraint)).map_err(|e| e.to_string())?;
        let config = mk_config();
        let timeout = CString::new(solver.config.timeout_ms.to_string()).unwrap();
        set_param(config, c"timeout".as_ptr(), timeout.as_ptr());
        let context = mk_context(config);
        del_config(config);
        if context.is_null() {
            return Err("Z3 context initialization failed".into());
        }
        set_handler(context, ignore_z3_error);
        let output = eval(context, query.as_ptr());
        let response = if output.is_null() {
            String::new()
        } else {
            CStr::from_ptr(output).to_string_lossy().into_owned()
        };
        let mut result = match response.trim() {
            "unsat" => SmtResult::Unsat,
            "unknown" => SmtResult::Unknown,
            "sat" => SmtResult::Sat(Vec::new()),
            _ => SmtResult::Error(format!("Z3 rejected query: {response}")),
        };
        if matches!(result, SmtResult::Sat(_)) && solver.config.produce_models {
            let symbols = SmtSolver::symbols(constraint);
            if !symbols.is_empty() {
                let values = symbols
                    .iter()
                    .map(|id| format!("sym_{id}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let command = CString::new(format!("(get-value ({values}))")).unwrap();
                let output = eval(context, command.as_ptr());
                if output.is_null() {
                    result = SmtResult::Error("Z3 returned no model".into());
                } else {
                    let text = CStr::from_ptr(output).to_string_lossy();
                    let tokens: Vec<_> = text
                        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
                        .filter(|t| !t.is_empty())
                        .collect();
                    let model: Vec<_> = tokens
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .filter(|pair| pair[0].starts_with("sym_") && pair[1].starts_with("#x"))
                        .map(|pair| SmtModelValue {
                            variable: pair[0].to_string(),
                            value: pair[1].to_string(),
                        })
                        .collect();
                    result = if model.len() == symbols.len() {
                        SmtResult::Sat(model)
                    } else {
                        SmtResult::Error(format!("Unrecognized Z3 model: {text}"))
                    };
                }
            }
        }
        if get_error(context) != 0 && !matches!(result, SmtResult::Error(_)) {
            result = SmtResult::Error("Z3 reported an API error".into());
        }
        del_context(context);
        Ok(result)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolverResult {
    Sat(Vec<u8>),
    Unsat,
    Unknown,
    Error(String),
}
pub trait Z3Backend: std::fmt::Debug {
    fn create_context(&mut self) -> Result<(), String>;
    fn assert_constraint(&mut self, constraint: &SymbolicValue) -> Result<(), String>;
    fn check_sat(&mut self) -> Result<SolverResult, String>;
    fn push(&mut self) -> Result<(), String>;
    fn pop(&mut self) -> Result<(), String>;
    fn get_model_value(&self, var_name: &str) -> Option<String>;
    fn reset(&mut self);
    fn set_timeout(&mut self, ms: u64);
}
#[derive(Debug, Clone)]
pub struct Z3NativeBackend {
    solver: SmtSolver,
    constraint: PathConstraint,
    scopes: Vec<usize>,
    model: Vec<SmtModelValue>,
}
impl Z3NativeBackend {
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            solver: SmtSolver::new(crate::smt::SmtConfig {
                timeout_ms,
                ..Default::default()
            }),
            constraint: PathConstraint::new(),
            scopes: Vec::new(),
            model: Vec::new(),
        }
    }
}
impl Z3Backend for Z3NativeBackend {
    fn create_context(&mut self) -> Result<(), String> {
        self.reset();
        Ok(())
    }
    fn assert_constraint(&mut self, constraint: &SymbolicValue) -> Result<(), String> {
        self.model.clear();
        self.constraint.add_condition(constraint.clone());
        Ok(())
    }
    fn check_sat(&mut self) -> Result<SolverResult, String> {
        self.model.clear();
        Ok(match self.solver.check_sat(&self.constraint) {
            SmtResult::Sat(model) => {
                self.model = model;
                SolverResult::Sat(serde_json::to_vec(&self.model).map_err(|e| e.to_string())?)
            }
            SmtResult::Unsat => SolverResult::Unsat,
            SmtResult::Unknown => SolverResult::Unknown,
            SmtResult::Error(error) => SolverResult::Error(error),
        })
    }
    fn push(&mut self) -> Result<(), String> {
        self.scopes.push(self.constraint.conditions.len());
        Ok(())
    }
    fn pop(&mut self) -> Result<(), String> {
        let count = self.scopes.pop().ok_or("No solver scope to pop")?;
        self.constraint.conditions.truncate(count);
        self.model.clear();
        Ok(())
    }
    fn get_model_value(&self, var_name: &str) -> Option<String> {
        self.model
            .iter()
            .find(|v| v.variable == var_name)
            .map(|v| v.value.clone())
    }
    fn reset(&mut self) {
        self.constraint = PathConstraint::new();
        self.scopes.clear();
        self.model.clear();
    }
    fn set_timeout(&mut self, ms: u64) {
        self.solver.config.timeout_ms = ms;
    }
}
#[derive(Debug, Clone)]
pub struct SmtLibBackend {
    native: Z3NativeBackend,
    pub script: String,
}
impl SmtLibBackend {
    pub fn new(timeout_ms: u64) -> Self {
        Self {
            native: Z3NativeBackend::new(timeout_ms),
            script: format!("(set-option :timeout {timeout_ms})\n"),
        }
    }
}
impl Z3Backend for SmtLibBackend {
    fn create_context(&mut self) -> Result<(), String> {
        self.native.create_context()
    }
    fn assert_constraint(&mut self, c: &SymbolicValue) -> Result<(), String> {
        self.native.assert_constraint(c)
    }
    fn check_sat(&mut self) -> Result<SolverResult, String> {
        self.script = self
            .native
            .solver
            .constraint_to_smt_lib(&self.native.constraint);
        self.native.check_sat()
    }
    fn push(&mut self) -> Result<(), String> {
        self.native.push()
    }
    fn pop(&mut self) -> Result<(), String> {
        self.native.pop()
    }
    fn get_model_value(&self, name: &str) -> Option<String> {
        self.native.get_model_value(name)
    }
    fn reset(&mut self) {
        self.native.reset();
        self.script.clear();
    }
    fn set_timeout(&mut self, ms: u64) {
        self.native.set_timeout(ms);
    }
}
#[derive(Debug, Clone)]
pub enum SolverBackend {
    Native(Z3NativeBackend),
    SmtLib(SmtLibBackend),
}
#[derive(Debug, Clone)]
pub struct Z3Solver {
    pub backend: SolverBackend,
    pub incremental: bool,
}
impl Z3Solver {
    pub fn new_native(ms: u64) -> Self {
        Self {
            backend: SolverBackend::Native(Z3NativeBackend::new(ms)),
            incremental: true,
        }
    }
    pub fn new_smt_lib(ms: u64) -> Self {
        Self {
            backend: SolverBackend::SmtLib(SmtLibBackend::new(ms)),
            incremental: true,
        }
    }
    fn backend_mut(&mut self) -> &mut dyn Z3Backend {
        match &mut self.backend {
            SolverBackend::Native(b) => b,
            SolverBackend::SmtLib(b) => b,
        }
    }
    pub fn check(&mut self, constraint: &PathConstraint) -> SolverResult {
        let backend = self.backend_mut();
        if let Err(error) = backend.create_context() {
            return SolverResult::Error(error);
        }
        for condition in &constraint.conditions {
            if let Err(error) = backend.assert_constraint(condition) {
                return SolverResult::Error(error);
            }
        }
        backend.check_sat().unwrap_or_else(SolverResult::Error)
    }
    pub fn push(&mut self) {
        if self.incremental {
            let _ = self.backend_mut().push();
        }
    }
    pub fn pop(&mut self) {
        if self.incremental {
            let _ = self.backend_mut().pop();
        }
    }
    pub fn get_script(&self) -> Option<&str> {
        match &self.backend {
            SolverBackend::SmtLib(b) => Some(&b.script),
            _ => None,
        }
    }
}
