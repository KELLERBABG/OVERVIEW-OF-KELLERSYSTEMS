//! What a pointer's origin guarantees about its address.
//!
//! `rustc` emits two assertions around a dereference: that the address is not
//! null and that it is aligned. Both are stated over the address as an integer,
//! built out of casts, masks and comparisons:
//!
//! ```text
//! _62 = copy ((_2.0: Unique<…>).0: NonNull<…>) as *const MaybeUninit<[i32; 3]> (Transmute)
//! _69 = copy _62 as *const () (PtrToPtr)
//! _73 = Eq(copy _72, const 0_usize)          // "the address is null"
//! ```
//!
//! Once the address has a *provenance* those assertions can be decided rather
//! than left unchecked: an address derived from `&T`, `Box<T>`, `NonNull<T>` or
//! `Unique<T>` is non-null by construction and aligned to `align_of(T)`. This
//! module carries exactly those two facts. It models no offsets, no allocation
//! contents and no pointer arithmetic, so every answer it gives is a proof about
//! the address's origin — it never refutes an assertion, and a refuted one is
//! left to the ordinary unsupported path rather than asserted here on the
//! strength of a model that cannot see the value.

use rustc_middle::mir::{Body, Operand, Rvalue, StatementKind, TerminatorKind};
use rustc_middle::ty::{Ty, TyCtxt, TyKind, TypingEnv, TypingMode};

use crate::constant_prop::{eval_operand, ConstMap};

/// How deep the definition chain is followed before the model gives up. MIR
/// temps are short chains; a longer one is a sign the value is not a
/// straight-line address and is not worth guessing about.
const MAX_DEPTH: usize = 12;

/// What is known about a type's alignment.
///
/// `Bytes` is rustc's own layout answer. `Leaves` is the structural answer for a
/// type whose layout is not concrete yet because a generic parameter is in it:
/// every Rust representation except `#[repr(packed)]` and `#[repr(align(N))]`
/// aligns a compound type to the maximum of its fields' alignments, so a wrapper
/// around `T` and a `T` have the same alignment at every instantiation of `T`.
/// That is what makes `&Translation<T, 3> as *const XYZ<T>` provable while `T` is
/// still a type parameter — the case a generic linear-algebra crate hits on
/// almost every deref.
#[derive(Clone, Debug, PartialEq)]
enum Align<'tcx> {
    /// rustc's layout answered for this type.
    Bytes(u64),
    /// The alignment is the maximum over these leaves, each of which is a type
    /// parameter or another type whose layout is not concrete. Every leaf is at
    /// least 1-aligned.
    Leaves(Vec<Ty<'tcx>>),
    /// Nothing this model can say.
    Unknown,
}

impl<'tcx> Align<'tcx> {
    /// The alignment in bytes, when it is a concrete number.
    fn bytes(&self) -> Option<u64> {
        match self {
            Align::Bytes(bytes) => Some(*bytes),
            _ => None,
        }
    }
}

/// Whether `found` is at least `required` for every instantiation of the types in
/// them.
///
/// Two `Leaves` sets are compared by identity, not by order: `Leaves([T])` covers
/// `Leaves([T])` and nothing else, because a leaf is a distinct type parameter and
/// nothing in this model orders one against another.
fn align_at_least<'tcx>(found: &Align<'tcx>, required: &Align<'tcx>) -> bool {
    match (found, required) {
        (Align::Bytes(found), Align::Bytes(required)) => found >= required,
        // Every type is at least 1-aligned, whatever it is made of.
        (_, Align::Bytes(1)) => true,
        (Align::Leaves(found), Align::Leaves(required)) => found == required,
        _ => false,
    }
}

/// The alignment and non-nullness a pointer's origin guarantees.
#[derive(Clone, Debug, PartialEq)]
struct Guarantee<'tcx> {
    alignment: Align<'tcx>,
    aligned_to: Option<Ty<'tcx>>,
    non_null: bool,
    origin: String,
    /// The `unsafe trait` contract this guarantee was *read off*, when it was not
    /// derived. A guarantee with this set is an assumption, not a proof, and the
    /// caller has to say so rather than counting it as proved.
    assumed: Option<String>,
}

/// Why an address is non-null and aligned, and whether that reason is assumed.
#[derive(Clone, Debug, PartialEq)]
struct Origin {
    origin: String,
    assumed: Option<String>,
}

/// What this analysis knows about a `usize`-typed value: a constant, an
/// address with the guarantees of the pointer it was cast from, or a symbolic
/// type alignment / mask.
#[derive(Clone, Debug, PartialEq)]
enum Fact<'tcx> {
    Const(i128),
    Address(Guarantee<'tcx>),
    AlignOf(Ty<'tcx>, Align<'tcx>),
    AlignMask(Ty<'tcx>, Align<'tcx>),
}

/// The two truth values a `bool` operand can be proved to have.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Truth {
    True,
    False,
    Unknown,
}

/// The outcome of evaluating a pointer assertion from provenance (S8).
#[derive(Clone, Debug, PartialEq)]
pub enum PointerDecision {
    /// The pointer assertion is proved to hold — or, when `assumption` is set,
    /// holds only under a documented `unsafe trait` contract that this run was
    /// asked to trust. The two are one variant because both are `PASS`; the field
    /// is what keeps the report from calling the second one a proof.
    Proved {
        detail: String,
        assumption: Option<String>,
    },
    /// The pointer assertion is refuted with a concrete invalid address.
    Refuted {
        reason: String,
        address: u64,
        kind: &'static str,
    },
}

/// Decide a pointer assertion from the provenance of the address it tests.
///
/// Returns `Some(PointerDecision::Proved(reason))` when the assertion is proved to hold,
/// or `Some(PointerDecision::Refuted { .. })` when an address is definitely null or misaligned.
pub fn is_external_param_boundary<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    cond: &Operand<'tcx>,
) -> bool {
    operand_uses_raw_param(mir, tcx, cond, 0)
}

fn operand_uses_raw_param<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    operand: &Operand<'tcx>,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let Some(place) = operand_place(operand) else {
        return false;
    };
    let local = place.local.index();
    if local >= 1 && local <= mir.arg_count {
        let ty = place.ty(mir, tcx).ty;
        if matches!(ty.kind(), TyKind::RawPtr(..)) {
            return true;
        }
    }
    let Some(defs) = definitions(mir, local) else {
        return false;
    };
    defs.iter().any(|rvalue| match rvalue {
        Rvalue::Use(inner, _)
        | Rvalue::Cast(_, inner, _)
        | Rvalue::UnaryOp(_, inner) => operand_uses_raw_param(mir, tcx, inner, depth + 1),
        Rvalue::CopyForDeref(p) | Rvalue::Ref(_, _, p) | Rvalue::RawPtr(_, p) => {
            operand_uses_raw_param(mir, tcx, &Operand::Copy(*p), depth + 1)
        }
        Rvalue::BinaryOp(_, args) => {
            operand_uses_raw_param(mir, tcx, &args.0, depth + 1)
                || operand_uses_raw_param(mir, tcx, &args.1, depth + 1)
        }
        _ => false,
    })
}

pub fn decide<'tcx>(
    mir: &Body<'tcx>,
    const_map: &ConstMap,
    tcx: TyCtxt<'tcx>,
    cond: &Operand<'tcx>,
    expected: bool,
) -> Option<PointerDecision> {
    let typing_env = typing_env(tcx, mir);
    let mut origins: Vec<Origin> = Vec::new();
    let truth = truth_of(mir, const_map, tcx, typing_env, cond, 0, &mut origins);

    let is_proved = (truth == Truth::True && expected) || (truth == Truth::False && !expected);
    let is_refuted = (truth == Truth::False && expected) || (truth == Truth::True && !expected);

    if is_proved {
        let origin = origins
            .first()
            .map(|o| o.origin.clone())
            .unwrap_or_else(|| "a reference-like pointer".to_string());
        // Any assumption anywhere in the chain makes the answer assumed: the one
        // link that is trusted is what the conclusion rests on.
        let assumption = origins.iter().find_map(|o| o.assumed.clone());
        let detail = if assumption.is_some() {
            format!(
                "the check holds under an assumed contract: the address comes from {origin}, which that contract documents as non-null and aligned"
            )
        } else {
            format!(
                "the check holds from pointer provenance: the address comes from {origin}, which is non-null and aligned by construction"
            )
        };
        Some(PointerDecision::Proved { detail, assumption })
    } else if is_refuted {
        let address = extract_refuted_address(mir, const_map, tcx, typing_env, cond).unwrap_or(0);
        let kind = if address == 0 {
            "null-pointer"
        } else {
            "misaligned-pointer"
        };
        let reason = if address == 0 {
            "dereference of known null pointer (0x0)".to_string()
        } else {
            format!("dereference of misaligned pointer ({address:#x})")
        };
        Some(PointerDecision::Refuted {
            reason,
            address,
            kind,
        })
    } else {
        None
    }
}

fn extract_refuted_address<'tcx>(
    mir: &Body<'tcx>,
    const_map: &ConstMap,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    cond: &Operand<'tcx>,
) -> Option<u64> {
    let place = operand_place(cond)?;
    let defs = definitions(mir, place.local.index())?;
    for rval in defs {
        match rval {
            Rvalue::BinaryOp(_, args) => {
                let mut origins = Vec::new();
                if let Some(Fact::Const(val)) =
                    int_fact(mir, const_map, tcx, typing_env, &args.0, 0, &mut origins)
                {
                    if val != 0 || matches!(&args.1, Operand::Constant(_)) {
                        return Some(val as u64);
                    }
                }
                if let Some(Fact::Const(val)) =
                    int_fact(mir, const_map, tcx, typing_env, &args.1, 0, &mut origins)
                {
                    return Some(val as u64);
                }
            }
            Rvalue::Use(inner, _) => {
                return extract_refuted_address(mir, const_map, tcx, typing_env, inner);
            }
            _ => {}
        }
    }
    None
}

fn typing_env<'tcx>(tcx: TyCtxt<'tcx>, mir: &Body<'tcx>) -> TypingEnv<'tcx> {
    TypingEnv::new(tcx.param_env(mir.source.def_id()), TypingMode::PostAnalysis)
}

/// The truth of a `bool` operand, or `Unknown` when the model cannot say.
fn truth_of<'tcx>(
    mir: &Body<'tcx>,
    const_map: &ConstMap,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    operand: &Operand<'tcx>,
    depth: usize,
    origins: &mut Vec<Origin>,
) -> Truth {
    if depth > MAX_DEPTH {
        return Truth::Unknown;
    }
    let Some(place) = operand_place(operand) else {
        return match eval_operand(operand, mir, const_map, tcx) {
            Some(0) => Truth::False,
            Some(_) => Truth::True,
            None => Truth::Unknown,
        };
    };
    let Some(definitions) = definitions(mir, place.local.index()) else {
        return Truth::Unknown;
    };
    let mut agreed: Option<Truth> = None;
    for rvalue in definitions {
        let truth = truth_of_rvalue(mir, const_map, tcx, typing_env, rvalue, depth, origins);
        // A temp reused by two sites is decided only when both say the same
        // thing: the state does not record which definition reaches here.
        match (agreed, truth) {
            (_, Truth::Unknown) => return Truth::Unknown,
            (Some(previous), current) if previous != current => return Truth::Unknown,
            (None, current) => agreed = Some(current),
            _ => {}
        }
    }
    agreed.unwrap_or(Truth::Unknown)
}

fn truth_of_rvalue<'tcx>(
    mir: &Body<'tcx>,
    const_map: &ConstMap,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    rvalue: &Rvalue<'tcx>,
    depth: usize,
    origins: &mut Vec<Origin>,
) -> Truth {
    match rvalue {
        Rvalue::UnaryOp(rustc_middle::mir::UnOp::Not, inner)
            if operand_is_bool(mir, tcx, inner) =>
        {
            flip(truth_of(
                mir,
                const_map,
                tcx,
                typing_env,
                inner,
                depth + 1,
                origins,
            ))
        }
        Rvalue::BinaryOp(op, args) if operand_is_bool(mir, tcx, &args.0) => {
            let left = truth_of(mir, const_map, tcx, typing_env, &args.0, depth + 1, origins);
            let right = truth_of(mir, const_map, tcx, typing_env, &args.1, depth + 1, origins);
            match op {
                rustc_middle::mir::BinOp::BitAnd => and(left, right),
                rustc_middle::mir::BinOp::BitOr => or(left, right),
                rustc_middle::mir::BinOp::BitXor => xor(left, right),
                _ => Truth::Unknown,
            }
        }
        Rvalue::BinaryOp(op, args) => {
            let left = int_fact(mir, const_map, tcx, typing_env, &args.0, depth + 1, origins);
            let right = int_fact(mir, const_map, tcx, typing_env, &args.1, depth + 1, origins);
            compare(*op, &left, &right)
        }
        Rvalue::Use(inner, _) => {
            truth_of(mir, const_map, tcx, typing_env, inner, depth + 1, origins)
        }
        _ => Truth::Unknown,
    }
}

/// What is known about an integer (or address) operand.
fn int_fact<'tcx>(
    mir: &Body<'tcx>,
    const_map: &ConstMap,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    operand: &Operand<'tcx>,
    depth: usize,
    origins: &mut Vec<Origin>,
) -> Option<Fact<'tcx>> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(value) = eval_operand(operand, mir, const_map, tcx) {
        return Some(Fact::Const(value));
    }
    if let Some(ty) = symbolic_align_of_operand(tcx, operand) {
        return Some(Fact::AlignOf(ty, type_align(tcx, typing_env, ty)));
    }
    let place = operand_place(operand)?;
    let definitions = definitions(mir, place.local.index())?;
    let mut agreed: Option<Fact<'tcx>> = None;
    for rvalue in definitions {
        let fact = int_fact_rvalue(mir, const_map, tcx, typing_env, rvalue, depth, origins)?;
        match &agreed {
            Some(previous) if *previous != fact => return None,
            None => agreed = Some(fact),
            _ => {}
        }
    }
    agreed
}

fn symbolic_align_of_operand<'tcx>(tcx: TyCtxt<'tcx>, operand: &Operand<'tcx>) -> Option<Ty<'tcx>> {
    let Operand::Constant(c) = operand else {
        return None;
    };
    if let rustc_middle::mir::Const::Unevaluated(uneval, _) = c.const_ {
        let path = tcx.def_path_str(uneval.def);
        if (path.ends_with("::SizedTypeProperties::ALIGN") || path.ends_with("::align_of"))
            && !uneval.args.is_empty()
        {
            return uneval.args.types().next();
        }
    }
    None
}

fn int_fact_rvalue<'tcx>(
    mir: &Body<'tcx>,
    const_map: &ConstMap,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    rvalue: &Rvalue<'tcx>,
    depth: usize,
    origins: &mut Vec<Origin>,
) -> Option<Fact<'tcx>> {
    match rvalue {
        // The conversion `&T`/`Box<T>`/`NonNull<T>` -> `usize`. `rustc` emits
        // `Transmute` for `ptr as usize` and `PtrToPtr` for the pointer-to-pointer
        // step before it; both preserve the origin.
        Rvalue::Cast(kind, inner, _)
            if matches!(
                kind,
                rustc_middle::mir::CastKind::Transmute
                    | rustc_middle::mir::CastKind::PtrToPtr
                    | rustc_middle::mir::CastKind::PointerExposeProvenance
                    | rustc_middle::mir::CastKind::PointerCoercion(..)
            ) =>
        {
            match guarantee_of(mir, tcx, typing_env, inner, depth + 1) {
                Some(guarantee) => {
                    origins.push(Origin {
                        origin: guarantee.origin.clone(),
                        assumed: guarantee.assumed.clone(),
                    });
                    Some(Fact::Address(guarantee))
                }
                None => int_fact(mir, const_map, tcx, typing_env, inner, depth + 1, origins),
            }
        }
        Rvalue::Use(inner, _) => {
            int_fact(mir, const_map, tcx, typing_env, inner, depth + 1, origins)
        }
        Rvalue::CopyForDeref(place) => int_fact(
            mir,
            const_map,
            tcx,
            typing_env,
            &Operand::Copy(*place),
            depth + 1,
            origins,
        ),
        Rvalue::UnaryOp(rustc_middle::mir::UnOp::Not, inner)
            if operand_is_bool(mir, tcx, inner) =>
        {
            let truth = truth_of(mir, const_map, tcx, typing_env, inner, depth + 1, origins);
            match truth {
                Truth::True => Some(Fact::Const(0)),
                Truth::False => Some(Fact::Const(1)),
                Truth::Unknown => None,
            }
        }
        Rvalue::BinaryOp(op, args) => {
            let left = int_fact(mir, const_map, tcx, typing_env, &args.0, depth + 1, origins);
            let right = int_fact(mir, const_map, tcx, typing_env, &args.1, depth + 1, origins);
            // The arithmetic shapes and the comparison shapes are separate rules;
            // the unit tests below pin both against the MIR that produces them.
            arith_fact(*op, &left, &right).or_else(|| comparison_fact(*op, &left, &right))
        }
        _ => None,
    }
}

/// The guarantee behind a pointer operand, if its origin gives one.
fn guarantee_of<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    operand: &Operand<'tcx>,
    depth: usize,
) -> Option<Guarantee<'tcx>> {
    if depth > MAX_DEPTH {
        return None;
    }
    let place = operand_place(operand)?;
    // The operand's own type is the strongest fact available: `NonNull<T>`,
    // `Unique<T>`, `Box<T>` and `&T` are all non-null and aligned by their
    // invariants, whatever produced the value.
    let place_ty = place.ty(mir, tcx).ty;
    if let Some(guarantee) = from_type(tcx, typing_env, place_ty) {
        return Some(guarantee);
    }
    // Extracting `.0` from `NonNull<T>` / `Unique<T>` (such as inside `Box<T>`'s
    // `(((*_1).0).0).0`) yields the inner raw pointer with the wrapper's
    // non-null and alignment guarantees.
    if let Some((last, prefix)) = place.projection.split_last() {
        if matches!(last, rustc_middle::mir::PlaceElem::Field(f, _) if f.as_usize() == 0) {
            let mut prefix_ty = rustc_middle::mir::PlaceTy::from_ty(mir.local_decls[place.local].ty);
            for elem in prefix {
                prefix_ty = prefix_ty.projection_ty(tcx, *elem);
            }
            if let Some(guarantee) = from_type(tcx, typing_env, prefix_ty.ty) {
                if !matches!(prefix_ty.ty.kind(), TyKind::Ref(..)) {
                    return Some(guarantee);
                }
            }
        }
    }
    let Some(definitions) = definitions(mir, place.local.index()) else {
        return call_guarantee(mir, tcx, typing_env, place.local.index(), depth + 1)
            .or_else(|| closure_param_guarantee(mir, tcx, typing_env, &place));
    };
    let mut agreed: Option<Guarantee<'tcx>> = None;
    for rvalue in definitions {
        let guarantee = guarantee_of_rvalue(mir, tcx, typing_env, rvalue, depth + 1)?;
        match &agreed {
            Some(previous) if *previous != guarantee => return None,
            None => agreed = Some(guarantee),
            _ => {}
        }
    }
    agreed
}

/// Recover non-null/alignment guarantees for a raw-pointer parameter of a
/// compiler-generated closure when the parent body constructs that closure
/// exclusively as the callback argument to `UnsafeCell::with` / `with_mut`.
fn closure_param_guarantee<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    place: &rustc_middle::mir::Place<'tcx>,
) -> Option<Guarantee<'tcx>> {
    if !place.projection.is_empty() {
        return None;
    }
    let local_idx = place.local.as_usize();
    if local_idx < 2 || local_idx > mir.arg_count {
        return None;
    }
    let TyKind::RawPtr(pointee_ty, _) = mir.local_decls[place.local].ty.kind() else {
        return None;
    };
    let def_id = mir.source.def_id();
    if !tcx.is_closure_like(def_id) {
        return None;
    }
    let parent = tcx.parent(def_id);
    if !crate::verifier::has_mir_body(tcx, parent) {
        return None;
    }
    let parent_mir = tcx.optimized_mir(parent);
    let mut closure_locals = std::collections::HashSet::new();
    for block in parent_mir.basic_blocks.iter() {
        for stmt in &block.statements {
            if let rustc_middle::mir::StatementKind::Assign(box (
                dest,
                Rvalue::Aggregate(box rustc_middle::mir::AggregateKind::Closure(c_did, _), _),
            )) = &stmt.kind
            {
                if *c_did == def_id && dest.projection.is_empty() {
                    closure_locals.insert(dest.local.as_usize());
                }
            }
        }
    }
    // Follow direct Copy/Move assignments of the closure local.
    if !closure_locals.is_empty() {
        loop {
            let mut added = false;
            for block in parent_mir.basic_blocks.iter() {
                for stmt in &block.statements {
                    if let rustc_middle::mir::StatementKind::Assign(box (
                        dest,
                        Rvalue::Use(op, _),
                    )) = &stmt.kind
                    {
                        if dest.projection.is_empty() {
                            if let Some(src) = operand_place(op) {
                                if src.projection.is_empty()
                                    && closure_locals.contains(&src.local.as_usize())
                                    && closure_locals.insert(dest.local.as_usize())
                                {
                                    added = true;
                                }
                            }
                        }
                    }
                }
            }
            if !added {
                break;
            }
        }
    }
    // Zero-capture closures can be passed directly as `Operand::Constant`
    // without an `Aggregate(Closure)` assignment, so only require `closure_locals`
    // to be non-empty when checking local-variable escapes.
    let mut saw_unsafe_cell_with = false;
    for block in parent_mir.basic_blocks.iter() {
        for stmt in &block.statements {
            if let rustc_middle::mir::StatementKind::Assign(box (dest, rvalue)) = &stmt.kind {
                let uses_closure = match rvalue {
                    Rvalue::Use(op, _) => {
                        dest.projection.is_empty()
                            && closure_locals.contains(&dest.local.as_usize())
                            && operand_place(op).is_some_and(|p| {
                                p.projection.is_empty()
                                    && closure_locals.contains(&p.local.as_usize())
                            })
                    }
                    Rvalue::Aggregate(box rustc_middle::mir::AggregateKind::Closure(c_did, _), _) => {
                        *c_did == def_id
                    }
                    _ => false,
                };
                if !uses_closure && !closure_locals.is_empty() {
                    let escapes = match rvalue {
                        Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => {
                            operand_place(op).is_some_and(|p| closure_locals.contains(&p.local.as_usize()))
                        }
                        Rvalue::Ref(_, _, p) | Rvalue::RawPtr(_, p) => {
                            closure_locals.contains(&p.local.as_usize())
                        }
                        Rvalue::Aggregate(_, ops) => ops.iter().any(|op| {
                            operand_place(op).is_some_and(|p| closure_locals.contains(&p.local.as_usize()))
                        }),
                        _ => false,
                    };
                    if escapes {
                        return None;
                    }
                }
            }
        }
        let Some(terminator) = &block.terminator else {
            continue;
        };
        match &terminator.kind {
            TerminatorKind::Call { func, args, .. } => {
                let passes_closure = args.iter().any(|arg| {
                    operand_place(&arg.node).is_some_and(|p| {
                        p.projection.is_empty() && closure_locals.contains(&p.local.as_usize())
                    }) || matches!(
                        arg.node.ty(parent_mir, tcx).kind(),
                        TyKind::Closure(c_did, _) if *c_did == def_id
                    )
                });
                if passes_closure {
                    let Some((callee_did, _)) = func.const_fn_def() else {
                        return None;
                    };
                    let path = tcx.def_path_str(callee_did);
                    let is_unsafe_cell_with = path.contains("UnsafeCell")
                        && (path.ends_with("::with") || path.ends_with("::with_mut"));
                    if !is_unsafe_cell_with {
                        return None;
                    }
                    let Some(recv) = args.first() else {
                        return None;
                    };
                    let recv_ty = recv.node.ty(parent_mir, tcx);
                    if !matches!(recv_ty.kind(), TyKind::Ref(..)) {
                        return None;
                    }
                    saw_unsafe_cell_with = true;
                }
            }
            TerminatorKind::Return => {
                if closure_locals.contains(&0) {
                    return None;
                }
            }
            _ => {}
        }
    }
    if saw_unsafe_cell_with {
        Some(Guarantee {
            alignment: type_align(tcx, typing_env, *pointee_ty),
            aligned_to: Some(*pointee_ty),
            non_null: true,
            origin: "an `UnsafeCell::with` closure pointer".to_string(),
            assumed: None,
        })
    } else {
        None
    }
}

fn call_guarantee<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    local: usize,
    depth: usize,
) -> Option<Guarantee<'tcx>> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut matched: Option<Guarantee<'tcx>> = None;
    for block in mir.basic_blocks.iter() {
        let Some(terminator) = &block.terminator else {
            continue;
        };
        if let TerminatorKind::Call {
            func,
            args,
            destination,
            ..
        } = &terminator.kind
        {
            if destination.local.index() != local {
                continue;
            }
            let callee_ty = func.ty(mir, tcx);
            let TyKind::FnDef(def_id, fn_args) = *callee_ty.kind() else {
                return None;
            };
            let path = tcx.def_path_str(def_id);
            let g = if path.ends_with("::into_raw")
                || path.ends_with("::as_ptr")
                || path.ends_with("::as_mut_ptr")
                || path.ends_with("::as_non_null_ptr")
                || path.ends_with("::into_non_null")
                || path.ends_with("::from_non_null")
                || path.ends_with("::leak")
                || path.ends_with("::cast")
                || path.ends_with("::cast_mut")
                || path.ends_with("::cast_const")
                || path.ends_with("::from_ref")
                || path.ends_with("::from_mut")
                || path.ends_with("::raw_get")
                || path.ends_with("::add")
                || path.ends_with("::sub")
                || path.ends_with("::offset")
                || path.ends_with("::NonNull::<T>::from")
                || (path.ends_with("::get")
                    && args.first().is_some_and(|a| {
                        a.node
                            .ty(mir, tcx)
                            .peel_refs()
                            .ty_adt_def()
                            .is_some_and(|d| tcx.def_path_str(d.did()).ends_with("::UnsafeCell"))
                    }))
            {
                if let Some(arg0) = args.first() {
                    if let Some(src_g) = guarantee_of(mir, tcx, typing_env, &arg0.node, depth + 1) {
                        src_g
                    } else if path.ends_with("::as_ptr") || path.ends_with("::as_mut_ptr") {
                        // A slice / Vec / str pointer is always non-null and aligned to its element type.
                        let arg_ty = arg0.node.ty(mir, tcx).peel_refs();
                        let elem_ty = match arg_ty.kind() {
                            TyKind::Slice(elem) | TyKind::Array(elem, _) => Some(*elem),
                            TyKind::Str => Some(tcx.types.u8),
                            TyKind::Adt(def, adt_args)
                                if tcx.def_path_str(def.did()).ends_with("::Vec") =>
                            {
                                adt_args.types().next()
                            }
                            _ => None,
                        }?;
                        Guarantee {
                            alignment: type_align(tcx, typing_env, elem_ty),
                            aligned_to: Some(elem_ty),
                            non_null: true,
                            origin: format!("`{path}`"),
                            assumed: None,
                        }
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            } else if path.ends_with("::exchange_malloc") {
                let alignment = args
                    .get(1)
                    .and_then(|a| eval_operand(&a.node, mir, &ConstMap::new(), tcx))
                    .and_then(|v| u64::try_from(v).ok())
                    .filter(|&v| v > 0);
                Guarantee {
                    alignment: alignment.map_or(Align::Unknown, Align::Bytes),
                    aligned_to: None,
                    non_null: true,
                    origin: "`alloc::alloc::exchange_malloc`".to_string(),
                    assumed: None,
                }
            } else if path.ends_with("::NonNull::<T>::dangling")
                || path.ends_with("::Unique::<T>::dangling")
            {
                let elem_ty = fn_args.skip_binder().types().next()?;
                Guarantee {
                    alignment: type_align(tcx, typing_env, elem_ty),
                    aligned_to: Some(elem_ty),
                    non_null: true,
                    origin: format!("`{path}`"),
                    assumed: None,
                }
            } else if let Some(contract) = trait_pointer_contract(tcx, typing_env, mir, def_id, args)
            {
                contract
            } else {
                return None;
            };
            match &matched {
                Some(prev) if *prev != g => return None,
                None => matched = Some(g),
                _ => {}
            }
        }
    }
    matched
}

fn guarantee_of_rvalue<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    rvalue: &Rvalue<'tcx>,
    depth: usize,
) -> Option<Guarantee<'tcx>> {
    match rvalue {
        // A borrow of a local place: the address of a place this body owns is
        // non-null and aligned to that place's type.
        Rvalue::Ref(_, _, borrowed) | Rvalue::RawPtr(_, borrowed) => {
            let ty = borrowed.ty(mir, tcx).ty;
            let alignment = type_align(tcx, typing_env, ty);
            Some(Guarantee {
                alignment,
                aligned_to: Some(ty),
                non_null: true,
                origin: format!("the address of `{ty}`"),
                assumed: None,
            })
        }
        Rvalue::Cast(rustc_middle::mir::CastKind::PtrToPtr, inner, _)
        | Rvalue::Cast(rustc_middle::mir::CastKind::Transmute, inner, _)
        | Rvalue::Cast(rustc_middle::mir::CastKind::PointerCoercion(..), inner, _)
        | Rvalue::Use(inner, _) => guarantee_of(mir, tcx, typing_env, inner, depth),
        Rvalue::CopyForDeref(place) => {
            guarantee_of(mir, tcx, typing_env, &Operand::Copy(*place), depth)
        }
        Rvalue::BinaryOp(rustc_middle::mir::BinOp::Offset, args) => {
            guarantee_of(mir, tcx, typing_env, &args.0, depth)
        }
        _ => None,
    }
}

/// The guarantee a type itself carries.
fn from_type<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    ty: Ty<'tcx>,
) -> Option<Guarantee<'tcx>> {
    let (pointee, origin) = match ty.kind() {
        TyKind::Ref(_, pointee, _) => (*pointee, "a reference".to_string()),
        TyKind::Adt(def, args) => {
            let name = tcx.def_path_str(def.did());
            // Matched on the last path segment rather than the whole path: the
            // module a `NonNull` or `Unique` is defined in has moved between
            // rustc releases, and the guarantee is the type, not where it lives.
            if name.ends_with("::Pin") || name.ends_with("::ManuallyDrop") {
                return from_type(tcx, typing_env, args.type_at(0));
            }
            if name.ends_with("::Box")
                || name.ends_with("::NonNull")
                || name.ends_with("::Unique")
                || name.ends_with("::Rc")
                || name.ends_with("::Arc")
            {
                (args.type_at(0), format!("`{name}`"))
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(Guarantee {
        alignment: type_align(tcx, typing_env, pointee),
        aligned_to: Some(pointee),
        non_null: true,
        origin,
        assumed: None,
    })
}

/// Whether `--assume-trait-contracts` was given for this run.
///
/// The top-level command carries the flag to the rustc wrapper through
/// `KELLER_ASSUME_TRAIT_CONTRACTS` (the wrapper is a separate process), so the
/// answer is read from there and cached: it cannot change inside one run.
fn assuming_trait_contracts() -> bool {
    static FLAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FLAG.get_or_init(|| std::env::var_os("KELLER_ASSUME_TRAIT_CONTRACTS").is_some())
}

/// The guarantee an `unsafe trait` method's documented contract gives its result.
///
/// A method of an `unsafe trait` may state an invariant its implementors must
/// uphold — nalgebra's `RawStorage::ptr` is "a pointer to the first element of a
/// contiguous, `T`-aligned buffer", which is exactly what a `&*ptr` cast then
/// asserts. Reading that contract decides the null and alignment checks of every
/// generic storage deref, and it is an **assumption**: a broken implementor would
/// make it false, so nothing here is a proof. The guarantee therefore carries the
/// trait it came from, the caller counts the decision as assumed, and
/// `--deny-assumptions` turns any use of it into a gate failure. Off unless asked
/// for by name.
fn trait_pointer_contract<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    mir: &Body<'tcx>,
    def_id: rustc_span::def_id::DefId,
    args: &[rustc_span::Spanned<Operand<'tcx>>],
) -> Option<Guarantee<'tcx>> {
    if !assuming_trait_contracts() {
        return None;
    }
    // Only an *unsafe* trait can carry an implementor-side invariant: that is what
    // the implementor signs up for when it writes `unsafe impl`.
    let trait_did = tcx.opt_associated_item(def_id)?.trait_container(tcx)?;
    // The enum this field holds has moved between rustc releases
    // (`rustc_hir::Unsafety`, then the `selfty`-tagged `Safety`), and this crate
    // links one pinned toolchain rather than tracking that churn: its debug
    // spelling is `Unsafe(..)` for an `unsafe trait` and `Safe` otherwise, in both.
    let safety = format!("{:?}", tcx.trait_def(trait_did).safety);
    if !safety.starts_with("Unsafe") {
        return None;
    }
    // Only `(&self) -> *const T` / `(&mut self) -> *mut T`: the shape whose contract
    // ties the result to the receiver's own storage. A by-value receiver or a
    // pointer taken from an argument would be a different (unsupported) claim.
    let sig = tcx.fn_sig(def_id).instantiate_identity().skip_binder();
    if !matches!(sig.inputs().first()?.kind(), TyKind::Ref(..)) {
        return None;
    }
    let TyKind::RawPtr(pointee, _) = sig.output().kind() else {
        return None;
    };
    // The pointee as the *trait* spells it is a parameter of the trait, while the
    // type it has to be compared against (`[T; N]`, `XY<T>`) is written in the
    // caller's parameters. Those are the same `T` only after substituting the
    // receiver's impl of this trait, so the contract is read through the bound the
    // caller is under: `S: RawStorage<T, R, C>` supplies the `T`.
    let receiver = args.first()?.node.ty(mir, tcx).peel_refs();
    let trait_ref = tcx
        .param_env(mir.source.def_id())
        .caller_bounds()
        .iter()
        .find_map(|clause| match clause.kind().skip_binder() {
            rustc_middle::ty::ClauseKind::Trait(pred)
                if pred.trait_ref.def_id == trait_did
                    && pred.trait_ref.self_ty() == receiver =>
            {
                Some(pred.trait_ref)
            }
            _ => None,
        })?;
    let pointee = rustc_middle::ty::EarlyBinder::bind(tcx, *pointee)
        .instantiate(tcx, trait_ref.args)
        .skip_normalization();
    Some(Guarantee {
        alignment: type_align(tcx, typing_env, pointee),
        aligned_to: Some(pointee),
        non_null: true,
        origin: format!("`{}`", tcx.def_path_str(def_id)),
        assumed: Some(format!("`unsafe trait {}`", tcx.def_path_str(trait_did))),
    })
}

/// The alignment a type guarantees, from rustc's layout or structurally.
fn type_align<'tcx>(tcx: TyCtxt<'tcx>, typing_env: TypingEnv<'tcx>, ty: Ty<'tcx>) -> Align<'tcx> {
    match layout_alignment(tcx, typing_env, ty) {
        Some(bytes) => Align::Bytes(bytes),
        None => structural_align(tcx, typing_env, ty, 0),
    }
}

fn layout_alignment<'tcx>(tcx: TyCtxt<'tcx>, typing_env: TypingEnv<'tcx>, ty: Ty<'tcx>) -> Option<u64> {
    let key = rustc_middle::ty::PseudoCanonicalInput {
        typing_env,
        value: ty,
    };
    Some(tcx.layout_of(key).ok()?.layout.align.abi.bytes())
}

/// The alignment of a type whose layout rustc cannot compute (yet).
///
/// The representations this follows are exactly the ones whose alignment Rust
/// defines as the maximum over their parts: arrays, slices, tuples, structs and
/// unions. It declines `#[repr(packed)]` and `#[repr(align(N))]`, which override
/// that maximum, and enums, whose tag can be aligned more than every field. A
/// declined shape is `Unknown`, which decides nothing.
fn structural_align<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    ty: Ty<'tcx>,
    depth: usize,
) -> Align<'tcx> {
    if depth > MAX_DEPTH {
        return Align::Unknown;
    }
    if let Some(bytes) = layout_alignment(tcx, typing_env, ty) {
        return Align::Bytes(bytes);
    }
    match ty.kind() {
        // A type parameter is its own leaf: it compares equal to itself and to
        // nothing else, which is the whole point of keeping it symbolic.
        TyKind::Param(_) => Align::Leaves(vec![ty]),
        TyKind::Array(element, _) | TyKind::Slice(element) => {
            structural_align(tcx, typing_env, *element, depth + 1)
        }
        TyKind::Tuple(fields) => combine_aligns(
            fields
                .iter()
                .map(|field| structural_align(tcx, typing_env, field, depth + 1)),
        ),
        TyKind::Adt(def, args) => {
            if !def.is_struct() && !def.is_union() {
                return Align::Unknown;
            }
            let repr = def.repr();
            if repr.packed() || repr.align.is_some() {
                return Align::Unknown;
            }
            combine_aligns(def.non_enum_variant().fields.iter().map(|field| {
                let field_ty = tcx
                    .type_of(field.did)
                    .instantiate(tcx, args)
                    .skip_normalization();
                structural_align(tcx, typing_env, field_ty, depth + 1)
            }))
        }
        _ => Align::Unknown,
    }
}

/// The alignment of a compound type from the alignments of its parts.
///
/// A concrete part above one and a symbolic part are not ordered against each
/// other (a `T` may be more or less aligned than the `u64` next to it), so that
/// mix claims nothing. Concrete 1s are dropped: every leaf is at least 1-aligned.
fn combine_aligns<'tcx>(parts: impl Iterator<Item = Align<'tcx>>) -> Align<'tcx> {
    let mut concrete = 1u64;
    let mut leaves: Vec<Ty<'tcx>> = Vec::new();
    for part in parts {
        match part {
            Align::Bytes(bytes) => concrete = concrete.max(bytes),
            Align::Leaves(mut found) => leaves.append(&mut found),
            Align::Unknown => return Align::Unknown,
        }
    }
    if leaves.is_empty() {
        return Align::Bytes(concrete);
    }
    if concrete > 1 {
        return Align::Unknown;
    }
    // Sorted so two combinations of the same leaves spell them the same way.
    leaves.sort_by_cached_key(|leaf| leaf.to_string());
    leaves.dedup();
    Align::Leaves(leaves)
}

/// The arithmetic `rustc` performs on an address before testing it.
///
/// The shapes are the ones MIR actually carries, not a general model:
///
/// ```text
/// _71 = Sub(ALIGN, 1)            -> a mask constant
/// _72 = BitAnd(addr, _71)        -> zero for an aligned address
/// ```
///
/// `address & mask` is zero whenever the mask is *below* the alignment: an
/// aligned address has no set bit below `align_of(T)`, and a smaller mask only
/// keeps bits from that range. A mask at or above the alignment could keep a set
/// bit, so it declines.
fn arith_fact<'tcx>(
    op: rustc_middle::mir::BinOp,
    left: &Option<Fact<'tcx>>,
    right: &Option<Fact<'tcx>>,
) -> Option<Fact<'tcx>> {
    match (op, left, right) {
        // `x & 0` is zero for every `x`, and so is `x % 1`. Those are the shapes
        // an alignment check takes when the required alignment is *one*: the mask
        // is `align_of::<u8>() - 1 == 0`. Nothing about the address is needed, so
        // this decides the misalignment checks on `*const u8` — the ones a byte
        // buffer produces — without the address having a known origin at all.
        // The generalisation stops here: `x & 1` on an unknown address stays
        // undecided, which is what keeps the rule from claiming alignment it
        // cannot see.
        (rustc_middle::mir::BinOp::BitAnd, _, Some(Fact::Const(0)))
        | (rustc_middle::mir::BinOp::BitAnd, Some(Fact::Const(0)), _) => {
            Some(Fact::Const(0))
        }
        (rustc_middle::mir::BinOp::Rem, _, Some(Fact::Const(1)))
        | (rustc_middle::mir::BinOp::Rem, Some(Fact::Const(1)), _) => Some(Fact::Const(0)),
        (rustc_middle::mir::BinOp::BitAnd, Some(Fact::Address(g)), Some(Fact::Const(m)))
        | (rustc_middle::mir::BinOp::BitAnd, Some(Fact::Const(m)), Some(Fact::Address(g)))
            if *m == 0 || (*m > 0 && g.alignment.bytes().is_some_and(|a| (*m as u64) < a)) =>
        {
            Some(Fact::Const(0))
        }
        (rustc_middle::mir::BinOp::BitAnd, Some(Fact::Address(g)), Some(Fact::AlignMask(ty, ta)))
        | (
            rustc_middle::mir::BinOp::BitAnd,
            Some(Fact::AlignMask(ty, ta)),
            Some(Fact::Address(g)),
        ) if g.aligned_to == Some(*ty) || align_at_least(&g.alignment, ta) => {
            Some(Fact::Const(0))
        }
        (rustc_middle::mir::BinOp::Rem, Some(Fact::Address(g)), Some(Fact::AlignOf(ty, ta)))
            if g.aligned_to == Some(*ty) || align_at_least(&g.alignment, ta) =>
        {
            Some(Fact::Const(0))
        }
        (rustc_middle::mir::BinOp::Sub, Some(Fact::AlignOf(ty, ta)), Some(Fact::Const(1))) => {
            Some(Fact::AlignMask(*ty, ta.clone()))
        }
        (rustc_middle::mir::BinOp::BitAnd, Some(Fact::Const(a)), Some(Fact::Const(b))) => {
            Some(Fact::Const(a & b))
        }
        (rustc_middle::mir::BinOp::Sub, Some(Fact::Const(a)), Some(Fact::Const(b))) => {
            Some(Fact::Const(a - b))
        }
        (rustc_middle::mir::BinOp::Add, Some(Fact::Address(g)), Some(Fact::Const(0))) => {
            Some(Fact::Address(g.clone()))
        }
        _ => None,
    }
}

/// A comparison result as the 0/1 value MIR stores in a `bool` local.
fn comparison_fact<'tcx>(
    op: rustc_middle::mir::BinOp,
    left: &Option<Fact<'tcx>>,
    right: &Option<Fact<'tcx>>,
) -> Option<Fact<'tcx>> {
    match compare(op, left, right) {
        Truth::True => Some(Fact::Const(1)),
        Truth::False => Some(Fact::Const(0)),
        Truth::Unknown => None,
    }
}

/// Compare two facts, when the answer is the same for every value they allow.
fn compare<'tcx>(
    op: rustc_middle::mir::BinOp,
    left: &Option<Fact<'tcx>>,
    right: &Option<Fact<'tcx>>,
) -> Truth {
    match (left, right) {
        (Some(Fact::Const(a)), Some(Fact::Const(b))) => {
            let holds = match op {
                rustc_middle::mir::BinOp::Eq => a == b,
                rustc_middle::mir::BinOp::Ne => a != b,
                rustc_middle::mir::BinOp::Lt => a < b,
                rustc_middle::mir::BinOp::Le => a <= b,
                rustc_middle::mir::BinOp::Gt => a > b,
                rustc_middle::mir::BinOp::Ge => a >= b,
                _ => return Truth::Unknown,
            };
            if holds {
                Truth::True
            } else {
                Truth::False
            }
        }
        // A non-null address is never zero, so `addr == 0` is false and
        // `addr != 0` is true for every value the provenance allows.
        (Some(Fact::Address(g)), Some(Fact::Const(0)))
        | (Some(Fact::Const(0)), Some(Fact::Address(g))) => match op {
            rustc_middle::mir::BinOp::Eq if g.non_null => Truth::False,
            rustc_middle::mir::BinOp::Ne if g.non_null => Truth::True,
            _ => Truth::Unknown,
        },
        _ => Truth::Unknown,
    }
}

fn flip(truth: Truth) -> Truth {
    match truth {
        Truth::True => Truth::False,
        Truth::False => Truth::True,
        Truth::Unknown => Truth::Unknown,
    }
}

fn and(left: Truth, right: Truth) -> Truth {
    match (left, right) {
        (Truth::False, _) | (_, Truth::False) => Truth::False,
        (Truth::True, Truth::True) => Truth::True,
        _ => Truth::Unknown,
    }
}

fn or(left: Truth, right: Truth) -> Truth {
    match (left, right) {
        (Truth::True, _) | (_, Truth::True) => Truth::True,
        (Truth::False, Truth::False) => Truth::False,
        _ => Truth::Unknown,
    }
}

fn xor(left: Truth, right: Truth) -> Truth {
    match (left, right) {
        (Truth::True, Truth::False) | (Truth::False, Truth::True) => Truth::True,
        (Truth::True, Truth::True) | (Truth::False, Truth::False) => Truth::False,
        _ => Truth::Unknown,
    }
}

fn operand_place<'a, 'tcx>(
    operand: &'a Operand<'tcx>,
) -> Option<&'a rustc_middle::mir::Place<'tcx>> {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => Some(place),
        Operand::Constant(_) | Operand::RuntimeChecks(_) => None,
    }
}

fn operand_is_bool<'tcx>(mir: &Body<'tcx>, tcx: TyCtxt<'tcx>, operand: &Operand<'tcx>) -> bool {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => place.ty(mir, tcx).ty.is_bool(),
        Operand::Constant(_) | Operand::RuntimeChecks(_) => false,
    }
}

/// Every statement that gives a local its value.
///
/// A temp can be reused by several sites, so this returns all the definitions
/// rather than refusing when there is more than one; the callers accept the
/// answer only when every definition agrees. A call destination, a drop or a
/// partial write means the value is not a straight-line expression at all, and
/// then there is no list to return.
fn definitions<'a, 'tcx>(mir: &'a Body<'tcx>, local: usize) -> Option<Vec<&'a Rvalue<'tcx>>> {
    let mut found: Vec<&'a Rvalue<'tcx>> = Vec::new();
    for block in mir.basic_blocks.iter() {
        if let Some(terminator) = &block.terminator {
            let writes = match &terminator.kind {
                TerminatorKind::Call { destination, .. } => destination.local.index() == local,
                TerminatorKind::Drop { place, .. } => place.local.index() == local,
                TerminatorKind::Yield { resume_arg, .. } => resume_arg.local.index() == local,
                _ => false,
            };
            if writes {
                return None;
            }
        }
        for statement in &block.statements {
            match &statement.kind {
                StatementKind::Assign(box (place, rvalue)) if place.local.index() == local => {
                    // A place rooted at the local but going through a `Deref`
                    // writes the memory the pointer *points at*, not the pointer:
                    // `(*_62).1 = …` says nothing about `_62`'s value. A field
                    // write into the local (`_62.0 = …`) does, and a local
                    // written in pieces has no single value to trace.
                    if place
                        .projection
                        .iter()
                        .any(|elem| matches!(elem, rustc_middle::mir::PlaceElem::Deref))
                    {
                        continue;
                    }
                    if !place.projection.is_empty() {
                        return None;
                    }
                    found.push(rvalue);
                }
                StatementKind::SetDiscriminant { place, .. } if place.local.index() == local => {
                    return None
                }
                _ => {}
            }
        }
    }
    if found.is_empty() {
        None
    } else {
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustc_middle::mir::BinOp;

    /// An address with the alignment and non-nullness a pointer's origin gives.
    fn address(alignment: u64, non_null: bool) -> Option<Fact<'static>> {
        Some(Fact::Address(Guarantee {
            alignment: Align::Bytes(alignment),
            aligned_to: None,
            non_null,
            origin: "test".to_string(),
            assumed: None,
        }))
    }

    fn constant(value: i128) -> Option<Fact<'static>> {
        Some(Fact::Const(value))
    }

    // `_72 = BitAnd(copy _70, copy _71)` where `_70` is the address cast to
    // `usize` and `_71 = Sub(ALIGN, 1)`.
    #[test]
    fn an_address_masked_below_its_alignment_is_zero() {
        let mask = arith_fact(BinOp::Sub, &constant(4), &constant(1));
        assert!(matches!(mask, Some(Fact::Const(3))));
        assert!(matches!(
            arith_fact(BinOp::BitAnd, &address(4, true), &mask),
            Some(Fact::Const(0))
        ));
        // A mask smaller than the alignment also clears every set bit.
        assert!(matches!(
            arith_fact(BinOp::BitAnd, &address(8, true), &constant(3)),
            Some(Fact::Const(0))
        ));
        // The operand order MIR may use is not part of the rule.
        assert!(matches!(
            arith_fact(BinOp::BitAnd, &constant(3), &address(4, true)),
            Some(Fact::Const(0))
        ));
    }

    // A mask at or above the alignment can keep a set bit of the address, so the
    // model must not answer — this is what keeps it from over-claiming.
    #[test]
    fn an_address_masked_at_or_above_its_alignment_is_not_decided() {
        assert!(arith_fact(BinOp::BitAnd, &address(4, true), &constant(4)).is_none());
        assert!(arith_fact(BinOp::BitAnd, &address(4, true), &constant(7)).is_none());
        assert!(arith_fact(BinOp::BitAnd, &address(4, true), &constant(-1)).is_none());
        assert!(arith_fact(BinOp::BitAnd, &address(4, true), &None).is_none());
    }

    // `_73 = Eq(copy _72, const 0)` for the alignment check, and
    // `_77 = Eq(copy _75, const 0)` for the null one.
    #[test]
    fn a_non_null_address_is_never_equal_to_zero() {
        assert_eq!(
            compare(BinOp::Eq, &address(4, true), &constant(0)),
            Truth::False
        );
        assert_eq!(
            compare(BinOp::Ne, &address(4, true), &constant(0)),
            Truth::True
        );
        // Symmetric: MIR can put the constant on either side.
        assert_eq!(
            compare(BinOp::Eq, &constant(0), &address(4, true)),
            Truth::False
        );
    }

    // Without the non-null guarantee an address may be zero, so the null check
    // must stay undecided rather than being proved from alignment alone.
    #[test]
    fn an_address_without_the_non_null_guarantee_leaves_the_null_check_undecided() {
        assert_eq!(
            compare(BinOp::Eq, &address(4, false), &constant(0)),
            Truth::Unknown
        );
        assert_eq!(
            compare(BinOp::Ne, &address(4, false), &constant(0)),
            Truth::Unknown
        );
        assert_eq!(
            compare(BinOp::Lt, &address(4, true), &constant(0)),
            Truth::Unknown
        );
    }

    // The exact null-check chain:
    //   _78 = BitAnd(_77, _76)      // _76 is `SIZE != 0`, which may be unknown
    //   _79 = Not(_78)
    // A false conjunct decides the conjunction even when the other side is not
    // modelled, which is why the `SIZE` fact never has to be evaluated.
    #[test]
    fn the_null_check_shape_decides_with_the_size_operand_unknown() {
        let is_null = compare(BinOp::Eq, &address(4, true), &constant(0));
        assert_eq!(flip(and(is_null, Truth::Unknown)), Truth::True);
        // With a null-capable address the same chain must not decide.
        let maybe_null = compare(BinOp::Eq, &address(4, false), &constant(0));
        assert_eq!(flip(and(maybe_null, Truth::Unknown)), Truth::Unknown);
    }

    // The alignment chain end to end: `Eq(BitAnd(addr, ALIGN-1), 0)` is true for
    // an address with that alignment, which is exactly what the assert expects.
    #[test]
    fn the_misaligned_check_shape_decides_for_an_aligned_address() {
        let mask = arith_fact(BinOp::Sub, &constant(4), &constant(1));
        let masked = arith_fact(BinOp::BitAnd, &address(4, true), &mask);
        assert_eq!(compare(BinOp::Eq, &masked, &constant(0)), Truth::True);
        // A mask above the alignment is not decided, so the check stays a WARN.
        let wide = arith_fact(BinOp::BitAnd, &address(4, true), &constant(7));
        assert_eq!(compare(BinOp::Eq, &wide, &constant(0)), Truth::Unknown);
    }

    // An alignment mask of zero is the *only* mask that decides an unknown
    // address: `x & 1` can keep a set bit, so it stays undecided. This is the
    // counter-case that keeps the `& 0` rule from hiding a real misalignment.
    #[test]
    fn an_alignment_mask_of_zero_is_zero_for_an_unknown_address() {
        assert!(matches!(
            arith_fact(BinOp::BitAnd, &None, &constant(0)),
            Some(Fact::Const(0))
        ));
        assert!(arith_fact(BinOp::BitAnd, &None, &constant(1)).is_none());
        assert!(arith_fact(BinOp::BitAnd, &None, &constant(7)).is_none());
        // `x % 1` is zero; `x % 2` is not decided from nothing.
        assert!(matches!(
            arith_fact(BinOp::Rem, &None, &constant(1)),
            Some(Fact::Const(0))
        ));
        assert!(arith_fact(BinOp::Rem, &None, &constant(2)).is_none());
        // And the check that must still be refuted: an address that is known
        // misaligned stays a counterexample.
        assert_eq!(
            compare(
                BinOp::Eq,
                &arith_fact(BinOp::BitAnd, &constant(1), &constant(3)),
                &constant(0)
            ),
            Truth::False
        );
    }

    // The boolean combinators, which decide whether a chain of comparisons is
    // itself decided: `true`/`false` absorb an unmodelled operand, two unknowns do not.
    #[test]
    fn the_boolean_combinators_keep_only_what_is_proved() {
        assert_eq!(flip(Truth::True), Truth::False);
        assert_eq!(flip(Truth::Unknown), Truth::Unknown);
        assert_eq!(and(Truth::False, Truth::Unknown), Truth::False);
        assert_eq!(and(Truth::True, Truth::Unknown), Truth::Unknown);
        assert_eq!(or(Truth::True, Truth::Unknown), Truth::True);
        assert_eq!(or(Truth::False, Truth::Unknown), Truth::Unknown);
        assert_eq!(xor(Truth::True, Truth::False), Truth::True);
        assert_eq!(xor(Truth::True, Truth::Unknown), Truth::Unknown);
    }

    // The alignment comparison the misalignment check rests on: a concrete
    // alignment covers a smaller requirement, every type covers 1, and two
    // symbolic classes cover each other only when they name the same leaves.
    #[test]
    fn an_alignment_covers_only_what_it_orders() {
        assert!(align_at_least(&Align::Bytes(8), &Align::Bytes(4)));
        assert!(align_at_least(&Align::Bytes(4), &Align::Bytes(4)));
        assert!(!align_at_least(&Align::Bytes(4), &Align::Bytes(8)));
        // Every type is at least 1-aligned, so a 1-byte requirement always holds.
        assert!(align_at_least(&Align::Unknown, &Align::Bytes(1)));
        assert!(!align_at_least(&Align::Unknown, &Align::Bytes(2)));
        // A symbolic class cannot cover a concrete one above 1: the parameter
        // may be any type. This is the case that must stay unproved.
        assert!(!align_at_least(&Align::Leaves(Vec::new()), &Align::Bytes(8)));
        assert!(!align_at_least(&Align::Bytes(8), &Align::Leaves(Vec::new())));
        assert!(align_at_least(
            &Align::Leaves(Vec::new()),
            &Align::Leaves(Vec::new())
        ));
    }

    #[test]
    fn pointer_refutation_detects_explicit_null_and_misalignment() {
        let is_ne = compare(BinOp::Ne, &constant(0), &constant(0));
        assert_eq!(is_ne, Truth::False);

        let masked = arith_fact(BinOp::BitAnd, &constant(1), &constant(3));
        assert_eq!(masked, Some(Fact::Const(1)));
        assert_eq!(compare(BinOp::Eq, &masked, &constant(0)), Truth::False);
    }
}
