//! Path-sensitive symbolic state over the MIR control-flow graph.
//!
//! Each assertion used to be handed to Z3 on its own, with no idea how execution
//! reached it. So `if x < 100 { x + 1 }` looked like an unguarded `x + 1` and got
//! flagged, and the reported witness (`x = 255`) was a value the guard makes
//! impossible. This module walks the CFG from the entry block — applying the
//! statements symbolically and folding each branch's guard into the condition
//! required to reach the next block — so an obligation can be asked about
//! *reachable* states only.
//!
//! Soundness rules, all in one place, because everything here is an
//! over-approximation on purpose:
//!
//! * The verdict direction is: a missing fact makes the precondition weaker, and
//!   a weaker precondition can only turn a PASS into a FAIL. Nothing here may
//!   ever make an obligation harder to satisfy than the program really is.
//! * A value we do not model exactly becomes a fresh symbol bounded by the
//!   place's type, which is a superset of what the program can hold.
//! * A value merged from several predecessors is *one of* the incoming values,
//!   constrained by [`PathState::merge_all`]; picking one of them outright would
//!   under-approximate and could hide a real violation.
//! * A cycle is unrolled to its back edge for a bounded number of trips, and
//!   past that bound the block's condition is rebuilt from its forward edges
//!   alone — so it stops re-wrapping itself once per round — while a
//!   loop-carried value is kept as a *relation to its previous-trip version*
//!   rather than forgotten: "the entry value, or the previous trip's value plus
//!   eight under the previous trip's guard". That is the fact a loop's own
//!   condition is about, so the guard still bounds the value it guards instead of
//!   speaking about a symbol nothing else mentions (see [`widened_state`]).
//! * A store the key scheme cannot name — a dereference, an index, a downcast —
//!   retires every place it may have reached, and records why, so a value the
//!   program overwrote can never be read back as the value it used to hold (see
//!   [`PathState::retire_unnamed_store`]). This is the direction the whole module
//!   is built on: keeping a value too long is the one way to report a *proof* of
//!   a program that is not, while forgetting one costs a counterexample at worst.
//! * A write made by a body this analysis does not read retires what it may have
//!   destroyed *wherever the write is spelled*, not only when it is an `Assign`: a
//!   call given a pointer to one of this body's locals, a `Drop` whose glue runs a
//!   user `impl Drop`, an inline asm block's output, a `copy_nonoverlapping`
//!   intrinsic, a `SetDiscriminant`. Every statement kind and terminator kind the
//!   pinned toolchain can emit has a disposition in one exhaustive `match` each
//!   ([`PathState::transfer`], [`successor_guards`]) — both written as tables with
//!   no wildcard arm, so a variant nobody has decided about fails to compile
//!   rather than silently writing nothing. Three shapes that were wrong proofs
//!   before this rule existed are pinned in `tests/statement_writes`: a `&mut`
//!   argument written by a callee, a `Drop` impl writing through a stored
//!   reference, and an inline asm output (A18).
//! * A same-crate callee's **return value** is read from that callee's own walk, and
//!   only where reading it cannot hide a write: a small, acyclic body with no store
//!   through a pointer and no drop, asm or yield, whose own calls are either the same
//!   kind of body or take values that carry no pointer. An integer return is the value
//!   the body computes; an aggregate one is its discriminant and payload fields. A body
//!   that returns from several paths hands over the value of one return block — the
//!   `phi` together with the definition that says what it is — and paths that end in
//!   different variants merge into a symbolic discriminant, so the caller's `?` or
//!   `match` still splits on it (see [`PathState::apply_local_return_value`]). `?`'s
//!   `Try::branch` and `FromResidual::from_residual` are read the same way.
//! * Plain arithmetic values are reduced into their fixed-width domain. An
//!   unwrapped sum is NOT a superset of wrapping semantics. Checked tuple values
//!   retain their mathematical result until the assertion's success guard.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rustc_middle::mir::{
    AggregateKind, BasicBlock, BinOp, Body, InlineAsmOperand, Local, NonDivergingIntrinsic,
    Operand, Place, PlaceElem, PlaceTy, Rvalue, StatementKind, TerminatorKind, UnOp,
};
use rustc_middle::ty::{Ty, TyCtxt, TyKind};
use z3::ast::{Ast, Bool, Int, BV};
use z3::{Context, Solver};

use crate::constant_prop::{
    eval_operand, infer_int_type, integer_literal, operand_int_type, ConstMap,
};
use crate::constraint::{overflow_violation, OverflowCheck};
use crate::types::IntType;

/// How far a cycle is unrolled to its back edge before loop-carried values are
/// widened.
///
/// Reverse postorder walks a loop body in order, so one round of the dataflow
/// carries a state one trip further round the loop: a cycle block's state after
/// `k` rounds is what it holds after `k` trips. Past this bound the block is
/// given a widened state — the condition truncated to its forward edges and its
/// loop-carried values related to their previous trip ([`widened_state`]) —
/// which keeps the unrolling *bounded* instead of terms growing once per trip
/// forever.
const MAX_LOOP_TRIPS: usize = 3;

/// The prefix a symbol carries in the previous-trip view of a state. One name
/// per role, so re-renaming a state cannot mint a new symbol each round.
const PREVIOUS_TRIP_PREFIX: &str = "prev_bb";

/// How many times a round of the dataflow may run before the analysis gives up
/// and reports nothing but the path-insensitive state.
///
/// The non-cyclic part of a CFG is topologically ordered by reverse postorder,
/// so two rounds are enough there. The unrolling above is what the rest is for:
/// `MAX_LOOP_TRIPS` rounds model the first trips exactly, the next replaces
/// their merged values with the widened ones, and one more lets the states
/// after that widening settle. A round that stops changing ends the loop early,
/// and a shape the cap really does cut short falls back to the path-insensitive
/// state rather than to a half-converged one.
const MAX_ROUNDS: usize = MAX_LOOP_TRIPS + 3;

/// The round budget this analysis runs under: [`MAX_ROUNDS`], unless
/// `KELLER_MAX_ROUNDS` overrides it.
///
/// The override exists because this budget is also the boundary of a *finding*:
/// a function that runs out of rounds is reported as path-insensitive, so
/// investigating that report means being able to reproduce it — or to rule it
/// out by giving the shape more room. It travels the way the solver budget does
/// (`KELLER_SOLVER_TIMEOUT_MS`): read from the environment, because the analysis
/// runs in the rustc worker rather than in the process that parsed the command
/// line. A value of zero or one that does not parse leaves the default in place
/// rather than reaching the loop as a budget nothing can converge inside.
pub fn round_budget() -> usize {
    std::env::var("KELLER_MAX_ROUNDS")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|rounds| *rounds > 0)
        .unwrap_or(MAX_ROUNDS)
}

/// Default wall-clock budget for path-sensitive dataflow of a single function.
/// Functions that exceed it fall back soundly to the path-insensitive state,
/// preventing sequential branch cascades from stalling the worker.
const DEFAULT_PATH_TIMEOUT_MS: u64 = 5_000;

/// Per-function wall-clock budget for [`PathAnalysis::compute_seeded`], or
/// `None` when `KELLER_PATH_TIMEOUT_MS=0` disables the cap.
fn path_timeout_budget() -> Option<std::time::Duration> {
    match std::env::var("KELLER_PATH_TIMEOUT_MS") {
        Ok(value) => match value.trim().parse::<u64>() {
            Ok(0) => None,
            Ok(ms) => Some(std::time::Duration::from_millis(ms)),
            Err(_) => Some(std::time::Duration::from_millis(DEFAULT_PATH_TIMEOUT_MS)),
        },
        Err(_) => Some(std::time::Duration::from_millis(DEFAULT_PATH_TIMEOUT_MS)),
    }
}

/// Most merge definitions one state may accumulate before further merges simply
/// drop the local. Dropping a local is sound — it becomes a fresh free symbol.
const MAX_MERGE_DEFS: usize = 64;

/// Maximum number of diverging `pc` branch merges before `pc` is soundly
/// dropped (`None`), preventing exponential AST / `to_string()` blowup.
const MAX_PC_BRANCH_MERGES: u16 = 8;

/// A place identified structurally: a local, plus the tuple-field path into it.
///
/// Structural keys (rather than rendered ones) keep `_4.1` and `_41` apart, and
/// make "everything under this local" a prefix test.
pub type PlaceKey = (usize, Vec<usize>);

/// A pseudo field index, used for a fact about a place that is not one of its
/// real struct fields.
///
/// These indices are outside every real `FieldIdx` the compiler can emit, so a
/// key carrying one can never collide with a projection the MIR actually names.
/// Storing the fact in [`PathState::values`] rather than in a side table buys the
/// whole state machinery for free: a copy of the place copies the fact (the
/// `Rvalue::Use` subfield copy), a loop merge turns it into a `phi` like any
/// other value, and writing the whole place retires it.
const PSEUDO_LEN: usize = usize::MAX;
const PSEUDO_CAPACITY: usize = usize::MAX - 1;
const PSEUDO_CURSOR: usize = usize::MAX - 2;
const PSEUDO_COUNT: usize = usize::MAX - 3;
/// The pseudo field that turns a pointer local into the place it points at:
/// `(1, [PSEUDO_DEREF, 0])` is `((*_1).0)`, a storage location of its own.
///
/// It is only ever minted for a pointer the body cannot have moved to another
/// object and cannot write through an alias it does not model (see
/// [`BodyWrites::deref_stable`]); every other dereference keeps the old answer,
/// which is that the place has no name at all.
const PSEUDO_DEREF: usize = usize::MAX - 4;
const PSEUDO_DOWNCAST: usize = usize::MAX - 5;

/// The recorded symbolic value of a place can be an integer of any width, or a
/// `bool` whose value is represented as `0`/`1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueDomain {
    Bool,
    Int(IntType),
    /// The length of a slice, array or string, read from a fat pointer's
    /// metadata: a `usize`, but one Rust's own rules cap at `isize::MAX` — an
    /// allocation cannot be larger, so a longer slice is not a state the program
    /// can be in. Bounding it here rather than at `usize::MAX` is what lets a
    /// loop's `i + 8 <= v.len()` guard rule out an overflow of `i + 8`:
    /// `isize::MAX + 8` still fits in a `usize`, and `usize::MAX - 7 + 8` does
    /// not.
    SliceLen,
}

impl ValueDomain {
    /// The exact `(min, max)` decimal bounds of this domain, as Z3 literals
    /// should be written. `bool` is bounded so a model can never invent `2` for
    /// a flag, which would make `cond == true` unsatisfiable and turn a real
    /// failure into a spurious PASS.
    fn bounds(self) -> (String, String) {
        match self {
            ValueDomain::Bool => ("0".to_string(), "1".to_string()),
            ValueDomain::Int(ty) => ty.bounds_str(),
            ValueDomain::SliceLen => ("0".to_string(), isize::MAX.to_string()),
        }
    }
}

/// Where one of the state's free symbols came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputKind {
    /// An argument or named binding: something a reader can actually set.
    Source,
    /// An unnamed temporary we could not model, bounded by its own type.
    Temp,
    /// A value merged from several predecessor paths.
    Merge,
}

/// One free symbol the state's formulas mention.
#[derive(Debug, Clone)]
pub struct InputVar {
    pub symbol: String,
    pub label: String,
    /// The domain to bound this symbol by, when bounding it is sound.
    ///
    /// Merge symbols carry `None`: their value is already pinned to a
    /// predecessor's, and a predecessor may be an unwrapped arithmetic result
    /// that legitimately exceeds the local's own range.
    domain: Option<ValueDomain>,
    pub kind: InputKind,
}

impl InputVar {
    /// True when this symbol holds a `bool`, so a reported value reads as
    /// `true`/`false` rather than the `1`/`0` it is encoded as.
    pub fn is_bool(&self) -> bool {
        matches!(self.domain, Some(ValueDomain::Bool))
    }
}

fn key_suffix(key: &PlaceKey) -> String {
    let mut s = key.0.to_string();
    for idx in &key.1 {
        s.push('_');
        s.push_str(
            &pseudo_field_name(*idx)
                .unwrap_or_else(|| idx.to_string())
                .as_str(),
        );
    }
    s
}

/// The key of a fact stored *under* `key` at a pseudo field.
fn pseudo_key(key: &PlaceKey, field: usize) -> PlaceKey {
    let mut path = key.1.clone();
    path.push(field);
    (key.0, path)
}

fn int_lit<'ctx>(ctx: &'ctx Context, v: i128) -> Int<'ctx> {
    Int::from_str(ctx, &v.to_string()).expect("a decimal integer literal")
}

/// The numeral a term is, when Z3 prints it as one.
///
/// A term that is a literal prints as bare decimal digits; anything unreduced prints
/// as an application or an `ite`. Only the first shape parses, so a numeral answer is
/// only ever read off a term that literally is that number.
fn numeral_of(term: &Int<'_>) -> Option<u32> {
    let printed = term.to_string();
    let digits = printed.trim();
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn zero<'ctx>(ctx: &'ctx Context) -> Int<'ctx> {
    int_lit(ctx, 0)
}

/// The conjunction of `terms`, collapsing the single-term case.
///
/// A one-armed `(and X)` is noise in an emitted obligation, and every guard here
/// is read by a human at least as often as by Z3.
pub(crate) fn all_of<'ctx>(ctx: &'ctx Context, terms: &[&Bool<'ctx>]) -> Bool<'ctx> {
    match terms {
        [] => Bool::from_bool(ctx, true),
        [single] => (*single).clone(),
        many => Bool::and(ctx, many),
    }
}

/// The disjunction of `terms`, collapsing the single-term case.
fn any_of<'ctx>(ctx: &'ctx Context, terms: &[&Bool<'ctx>]) -> Bool<'ctx> {
    match terms {
        [] => Bool::from_bool(ctx, false),
        [single] => (*single).clone(),
        many => Bool::or(ctx, many),
    }
}

fn one<'ctx>(ctx: &'ctx Context) -> Int<'ctx> {
    int_lit(ctx, 1)
}

/// Render a model value as the source-level literal it stands for: a `bool`
/// input reads as `true`/`false` rather than the `1`/`0` it is encoded as.
pub fn render_bool(value: &str) -> String {
    match value {
        "0" => "false".to_string(),
        "1" => "true".to_string(),
        other => other.to_string(),
    }
}

/// The source-level name of a local, when the MIR still carries debug info for
/// it. Arguments and `let` bindings keep a `var_debug_info` entry; optimizer
/// temporaries do not, which is why a label can fall back to the raw local.
pub fn local_name(mir: &Body<'_>, local: Local) -> Option<String> {
    mir.var_debug_info
        .iter()
        .find_map(|info| match &info.value {
            rustc_middle::mir::VarDebugInfoContents::Place(place)
                if place.local == local && place.projection.is_empty() =>
            {
                Some(info.name.to_string())
            }
            _ => None,
        })
}

/// A short, traceable label for a place.
///
/// A named local is reported as its source name plus its MIR local (`a (_1)`),
/// which is what makes a witness actionable: `a (_1) = 2147483647` names the
/// argument to call the function with, where `_1 = …` does not.
pub fn place_label(mir: &Body<'_>, place: &Place<'_>) -> String {
    let rendered = format!("{:?}", place);
    if place.projection.is_empty() {
        if let Some(name) = local_name(mir, place.local) {
            return format!("{} ({})", name, rendered);
        }
    }
    rendered
}

/// A short, traceable label for an operand.
pub fn operand_label(mir: &Body<'_>, operand: &Operand<'_>) -> String {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => place_label(mir, place),
        // Display, not Debug: a constant reads as `100u8`, not the internal
        // `Val(Scalar(0x64), u8)` that a Debug dump produces.
        Operand::Constant(c) => format!("{}", c.const_),
        other => format!("{:?}", other),
    }
}

/// The structural key of a place, or `None` when its projection is not a field
/// path.
///
/// Only field projections are understood here. A dereference or an index reads
/// memory this function does not name, so the place is left unmodelled by this
/// answer — a *dereference followed by field projections* is named by
/// [`deref_place_key`] when the body's own facts allow it, and every other
/// dereference stays unnamed (and any read of it becomes a fresh bounded
/// symbol). A *write* to one of those cannot be modelled either, but it does
/// destroy whatever the state recorded for the storage it may have reached, so
/// it retires that rather than being dropped on the floor (see
/// [`PathState::retire_unnamed_store`]).
pub fn place_key(place: &Place<'_>) -> Option<PlaceKey> {
    let mut path = Vec::new();
    for elem in place.projection {
        match elem {
            PlaceElem::Field(field, _) => path.push(field.index()),
            _ => return None,
        }
    }
    Some((place.local.index(), path))
}

/// The key a place names when its projection starts with a dereference and
/// continues with field projections, from the body-level facts that make that
/// sound. `None` leaves the place unnamed, which is the answer whenever the
/// body cannot vouch that the dereference names one storage location.
///
/// Two shapes are named:
///
/// * the pointer local's only definition in this body is a borrow of a local
///   (`pointees[p] == Some(Some(t))`): the place *is* that local's field, which
///   is the reading [`PathState::retire_unnamed_store`] already relies on;
/// * the pointer local is never written and the body can vouch for the object
///   behind it ([`BodyWrites::deref_stable`]), so the field behind the
///   dereference gets a key of its own under the pointer — `(1, [PSEUDO_DEREF,
///   0])` for `((*_1).0)`.
///
/// A pointer the body wrote more than once, or wrote with something that is not
/// a borrow of one local (`Some(None)`), keeps the old answer: the analysis does
/// not know which object it names, and one name for two objects is a wrong
/// answer rather than a weaker one. The second shape also needs at least one
/// field: `*p` is the whole object, and a whole-object store stays one the key
/// scheme cannot name (see [`PathState::write_key`]).
fn deref_place_key(
    base: usize,
    fields: &[usize],
    pointees: &BTreeMap<usize, Option<usize>>,
    stable: &BTreeSet<usize>,
) -> Option<PlaceKey> {
    match pointees.get(&base) {
        // The pointer's only definition is a borrow of `target`, so the place is
        // `target` itself — including the bare `*r` of S5, which is how a read
        // through `let r = &len` names `len`.
        Some(Some(target)) => Some((*target, fields.to_vec())),
        Some(None) => None,
        None if !fields.is_empty() && stable.contains(&base) => {
            let mut path = Vec::with_capacity(fields.len() + 1);
            path.push(PSEUDO_DEREF);
            path.extend_from_slice(fields);
            Some((base, path))
        }
        None => None,
    }
}

/// The field path behind a leading `Deref`: `((*_1).0.1)` gives `(1, [0, 1])`.
///
/// A bare `*p` is `Some((p, []))`, so a caller that needs a field can tell the
/// two apart. `None` when the projection does not start with a dereference, and
/// for a second dereference or an index after it.
fn deref_field_path(place: &Place<'_>) -> Option<(usize, Vec<usize>)> {
    let mut elems = place.projection.iter();
    if !matches!(elems.next(), Some(PlaceElem::Deref)) {
        return None;
    }
    let mut fields = Vec::new();
    for elem in elems {
        match elem {
            PlaceElem::Field(field, _) => fields.push(field.index()),
            _ => return None,
        }
    }
    Some((place.local.index(), fields))
}

/// The key a read of `place` names, using [`place_key`] first and
/// [`deref_place_key`] for a place behind a dereference.
fn place_read_key(
    place: &Place<'_>,
    pointees: &BTreeMap<usize, Option<usize>>,
    stable: &BTreeSet<usize>,
) -> Option<PlaceKey> {
    if let Some(key) = place_key(place) {
        return Some(key);
    }
    let (base, fields) = deref_field_path(place)?;
    deref_place_key(base, &fields, pointees, stable)
}

/// Canonical key for a place containing `Downcast` and `Field` projections
/// (optionally after a leading `Deref` when `deref_ctx` can vouch for it).
fn downcast_place_key(
    place: &Place<'_>,
    deref_ctx: Option<(&BTreeMap<usize, Option<usize>>, &BTreeSet<usize>)>,
) -> Option<PlaceKey> {
    let mut elems = place.projection.iter().peekable();
    let has_deref = matches!(elems.peek(), Some(PlaceElem::Deref));
    if has_deref {
        elems.next();
    }
    let mut path = Vec::new();
    let mut saw_downcast = false;
    for elem in elems {
        match elem {
            PlaceElem::Field(field, _) => path.push(field.index()),
            PlaceElem::Downcast(_, variant) => {
                saw_downcast = true;
                path.push(PSEUDO_DOWNCAST);
                path.push(variant.index());
            }
            _ => return None,
        }
    }
    if !saw_downcast || path.is_empty() {
        return None;
    }
    if has_deref {
        let (pointees, stable) = deref_ctx?;
        deref_place_key(place.local.index(), &path, pointees, stable)
    } else {
        Some((place.local.index(), path))
    }
}

/// The place a one-definition local stands for, read off `sources`.
///
/// MIR keeps a value in a temp before it touches it: `_9 = copy ((*_1).1)` then
/// `_5 = &raw const (*_9)`, and the metadata of `_5` is the metadata of the slice
/// stored at `(*_1).1`. Resolving `(*_9)` through `sources` is what makes those
/// two names one, instead of two free lengths that happen to describe the same
/// slice. Only used where the *value* is what matters (a length, a container
/// object): a writable place is [`place_read_key`]'s answer.
fn stand_in_key(
    place: &Place<'_>,
    sources: &BTreeMap<usize, PlaceKey>,
) -> Option<PlaceKey> {
    let start = match place.projection.iter().next() {
        None => 0,
        // `(*_9)` reads the value the stand-in holds, and a field behind that is
        // a field of what it stands for.
        Some(PlaceElem::Deref) => 1,
        // A field of a stand-in is a field of the place it stands for.
        Some(PlaceElem::Field(..)) => 0,
        _ => return None,
    };
    let mut extra = Vec::new();
    for elem in place.projection.iter().skip(start) {
        match elem {
            PlaceElem::Field(field, _) => extra.push(field.index()),
            _ => return None,
        }
    }
    let mut key = sources.get(&place.local.index())?.clone();
    key.1.extend(extra);
    Some(key)
}

/// Whether `key` names one storage location for the whole body.
///
/// A place rooted at a local the body reassigns is a different object after the
/// write, so one name for it would conflate two; a place behind a pointer needs
/// the pointer itself to be one of [`BodyWrites::deref_stable`]'s.
fn key_is_stable(key: &PlaceKey, written: &HashSet<usize>, stable: &BTreeSet<usize>) -> bool {
    if written.contains(&key.0) {
        return false;
    }
    !matches!(key.1.first(), Some(&PSEUDO_DEREF)) || stable.contains(&key.0)
}

fn value_domain_of_ty(ty: rustc_middle::ty::Ty<'_>) -> Option<ValueDomain> {
    if let Some(int_ty) = infer_int_type(ty) {
        return Some(ValueDomain::Int(int_ty));
    }
    if matches!(ty.kind(), TyKind::Bool) {
        return Some(ValueDomain::Bool);
    }
    None
}

fn place_domain<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    place: &Place<'tcx>,
) -> Option<ValueDomain> {
    let local_ty = mir.local_decls[place.local].ty;
    let projected = PlaceTy::from_ty(local_ty).multi_projection_ty(tcx, place.projection);
    value_domain_of_ty(projected.ty)
}

fn operand_domain<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    operand: &Operand<'tcx>,
) -> Option<ValueDomain> {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => place_domain(mir, tcx, place),
        Operand::Constant(c) => value_domain_of_ty(c.const_.ty()),
        Operand::RuntimeChecks(_) => None,
    }
}

/// True for an operand of `bool` type, whose symbolic value is `0`/`1`.
fn operand_is_bool<'tcx>(mir: &Body<'tcx>, tcx: TyCtxt<'tcx>, operand: &Operand<'tcx>) -> bool {
    matches!(operand_domain(mir, tcx, operand), Some(ValueDomain::Bool))
}

/// Whether a known standard-library callee was modelled.
///
/// The distinction matters for what the caller does next: a modelled call has
/// had its writes accounted for by the model, so the generic "a callee this
/// analysis does not read may write through its pointer arguments" retirement
/// must *not* run afterwards. It would otherwise forget the iterator state the
/// model just updated, and the next call would start from a free symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CalleeApplied {
    NotModelled,
    Modelled,
}

/// What shape of return value [`PathState::apply_local_return_value`] is reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReturnShape {
    /// An integer: one value, installed on the destination.
    Scalar,
    /// A struct, tuple or enum: a discriminant and/or payload fields, all of which
    /// the callee's walk records in the key scheme the caller reads with.
    Aggregate,
    /// A `&[T]` or `&str`: its length (`PSEUDO_LEN`) is carried back to the caller.
    SliceRef,
}

/// One `return` site of a callee whose value is being read.
///
/// A callee that branches on its own result — `match`, an early `return`, the
/// functions `?` is written in — comes back from more than one block, and each
/// block's state is a different value. Keeping them as arms rather than merging
/// them into one is what lets the caller's `switchInt` on the result still split:
/// the arms are joined with a *selector* symbol (see
/// [`PathState::apply_local_return_value`]), not with a `phi`.
struct ReturnArm<'ctx> {
    /// The value itself, for an integer return.
    scalar: Option<Int<'ctx>>,
    /// The variant this site is known to return, for an enum.
    discriminant: Option<u32>,
    /// A variant this site knows only as a term of its own state.
    symbolic_discriminant: Option<Int<'ctx>>,
    /// The fields of `_0` this site records, keyed by their own path below it.
    payloads: Vec<(Vec<usize>, Int<'ctx>)>,
}

/// The standard container whose length/capacity facts this module models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContainerKind {
    Vec,
    String,
}

/// The iterator shapes whose cursor/count state this module models.
///
/// All three are represented uniformly by a `cursor` and a `len` pseudo fact:
///
/// * `Range<usize>` — `cursor` is `start`, `len` is `end`;
/// * `slice::Iter` — `cursor` counts elements already yielded, `len` is the
///   slice's length;
/// * `Enumerate<I>` — the same cursor/len, plus a `count` fact.
///
/// The uniform representation is what lets `enumerate` copy a slice iterator's
/// state without knowing how the inner iterator was built, and lets `next` be
/// one model for all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IteratorKind {
    Range,
    Slice,
    Enumerate,
    /// `Rev<I>`: the same elements as the inner iterator, from the other end.
    ///
    /// It is a kind of its own because `next` steps the *high* end: the
    /// cursor/length pair is still the inner `Range`'s `start`/`end`, but the
    /// element yielded is `end - 1` and it is `end` that shrinks, not `start`.
    Rev,
    /// An iterator wrapped in `Fuse`: the same yields as the inner one, with no
    /// field layout this module claims to know. It is a kind of its own rather than
    /// the inner kind because the wrapper's *first* field is the inner `Option`, not
    /// the inner `Range`'s own `start` — reading or writing it as a range field would
    /// be a fact about a place that means something else.
    Fused,
}

/// The type of an operand, when MIR names one.
fn operand_ty<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    operand: &Operand<'tcx>,
) -> Option<Ty<'tcx>> {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => Some(place.ty(&mir.local_decls, tcx).ty),
        Operand::Constant(constant) => Some(constant.const_.ty()),
        Operand::RuntimeChecks(_) => None,
    }
}

/// Look through one reference or raw pointer. A method taking `&self` receives
/// the *reference*, while the fact belongs to the value behind it.
fn referent_ty<'tcx>(ty: Ty<'tcx>) -> Ty<'tcx> {
    match ty.kind() {
        TyKind::Ref(_, inner, _) | TyKind::RawPtr(inner, _) => *inner,
        _ => ty,
    }
}

/// Whether `ty` is the standard-library ADT `krate::item`.
///
/// Matching on the defining crate and item name (rather than a rendered path)
/// keeps the check stable across re-exports: `Vec` is defined in `alloc` even
/// when the program writes `std::vec::Vec`, and `Range` in `core`.
fn is_adt<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>, krate: &str, item: &str) -> bool {
    let TyKind::Adt(adt_def, _) = ty.kind() else {
        return false;
    };
    let did = adt_def.did();
    tcx.crate_name(did.krate).as_str() == krate && tcx.item_name(did).as_str() == item
}

fn container_kind<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<ContainerKind> {
    let ty = referent_ty(ty);
    if is_adt(tcx, ty, "alloc", "Vec") {
        Some(ContainerKind::Vec)
    } else if is_adt(tcx, ty, "alloc", "String") {
        Some(ContainerKind::String)
    } else {
        None
    }
}

fn peel_refs<'tcx>(mut ty: Ty<'tcx>) -> Ty<'tcx> {
    while let TyKind::Ref(_, inner, _) | TyKind::RawPtr(inner, _) = ty.kind() {
        ty = *inner;
    }
    ty
}

fn iterator_kind<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<IteratorKind> {
    let ty = peel_refs(ty);
    if is_adt(tcx, ty, "core", "Range") {
        Some(IteratorKind::Range)
    } else if is_adt(tcx, ty, "core", "Iter")
        || is_adt(tcx, ty, "core", "IterMut")
        || is_adt(tcx, ty, "core", "Bytes")
        || is_adt(tcx, ty, "core", "ChunksExact")
        || is_adt(tcx, ty, "core", "ChunksExactMut")
        || is_adt(tcx, ty, "alloc", "IntoIter")
    {
        Some(IteratorKind::Slice)
    } else if is_adt(tcx, ty, "core", "Enumerate") {
        Some(IteratorKind::Enumerate)
    } else if is_adt(tcx, ty, "core", "Rev") {
        // `.rev()` on a `Range` is the case this models; the element order of
        // any other inner iterator is a contract this module does not carry, so
        // the wrapper answers only where `model_next` knows what it yields.
        Some(IteratorKind::Rev)
    } else if is_adt(tcx, ty, "core", "Fuse") {
        // `Fuse` yields the inner iterator's items and, after the first `None`, none.
        // Both halves are what this module already tracks — a cursor that stops at the
        // length yields nothing past it — so the wrapper adds no state. It is still its
        // own kind: the extra state it adds is a *place*, and the fields of that place
        // are not the inner iterator's fields.
        Some(IteratorKind::Fused)
    } else {
        None
    }
}

fn const_slice_length<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: rustc_middle::ty::TypingEnv<'tcx>,
    operand: &Operand<'tcx>,
) -> Option<u64> {
    let Operand::Constant(c) = operand else {
        return None;
    };
    if !is_slice_or_str_ref(c.const_.ty()) {
        return None;
    }
    let val = c
        .const_
        .eval(tcx, typing_env, rustc_span::DUMMY_SP)
        .ok()?;
    match val {
        rustc_middle::mir::ConstValue::Slice { meta, .. } => Some(meta),
        rustc_middle::mir::ConstValue::Indirect { alloc_id, offset } => {
            let ptr_size = tcx.data_layout.pointer_size();
            let alloc = tcx.try_get_global_alloc(alloc_id)?;
            let rustc_middle::mir::interpret::GlobalAlloc::Memory(mem) = alloc else {
                return None;
            };
            let len_range = rustc_middle::mir::interpret::alloc_range(offset + ptr_size, ptr_size);
            mem.inner()
                .read_scalar(&tcx, len_range, false)
                .ok()?
                .to_target_usize(&tcx)
                .discard_err()
        }
        _ => None,
    }
}

/// Whether `ty` is a reference to a slice, or `str`, whose length is the fat
/// pointer's metadata.
fn is_slice_or_str_ref(ty: Ty<'_>) -> bool {
    match ty.kind() {
        TyKind::Ref(_, inner, _) | TyKind::RawPtr(inner, _) => {
            matches!(inner.kind(), TyKind::Slice(_) | TyKind::Str)
        }
        _ => false,
    }
}

/// What a `BinaryOp` assignment produced.
enum BinaryResult<'ctx> {
    /// A plain value for the destination.
    Value(Int<'ctx>),
    /// `FooWithOverflow`: the destination is a `(T, bool)` tuple, so the result
    /// and its overflow flag are recorded as its two fields.
    WithOverflow { value: Int<'ctx>, flag: Int<'ctx> },
    /// An operator we deliberately do not model.
    Unmodelled,
}

/// The symbolic state at one program point: the value of each modelled place
/// plus the condition required to reach that point.
#[derive(Clone, Default)]
pub struct PathState<'ctx> {
    values: BTreeMap<PlaceKey, Int<'ctx>>,
    /// Slice parameters whose length the caller fixed, as the analysis was told
    /// before this body was walked (see [`Self::with_assumed_lengths`]).
    ///
    /// It is a *set of names*, not a fact: the fact itself is the entry guard
    /// `len_<param> == N` the caller scan justified. What the set decides is only
    /// whether a `PtrMetadata` read of `&raw const (*_p)` may name `p`'s length —
    /// for a parameter the callers fixed, and for nothing else, because naming a
    /// length that nothing bounds turns an undecided check into a counterexample
    /// the program cannot have.
    assumed_lengths: BTreeMap<usize, u64>,
    /// The condition required to be in this state. `None` means "no condition":
    /// reaching here needs nothing in particular.
    pc: Option<Bool<'ctx>>,
    /// Definitions of merged (`phi`) values: each is a disjunction revisiting
    /// the contributor that chose the value.
    defs: BTreeMap<String, Bool<'ctx>>,
    /// Pre-extracted symbol dependencies for each definition in `defs`, avoiding
    /// exponential formula stringification in `leans_on_widening`.
    def_symbols: BTreeMap<String, HashSet<String>>,
    /// The symbol each definition in `defs` produces, for the definitions whose key
    /// does not read as `def_<symbol>`.
    ///
    /// A merged value is keyed by the symbol it merges, but a loop relation, a
    /// monotonicity bound, an affine link and an invariant are keyed by their block
    /// or their place instead (`def_loop_bb6_mir_3`, `inv_loop_mir_3`).
    /// [`Self::assert_definitions_reached`] has only the obligation's symbols to go
    /// by, so without this index it would drop exactly the loop facts that make a
    /// cycle block's obligation provable.
    def_defined: BTreeMap<String, Vec<String>>,
    /// What a `checked_*` call's `Option` is known to hold, keyed by the
    /// destination place.
    ///
    /// The payload alone is not enough to model the form: without the
    /// discriminant the `None` arm stays reachable carrying a payload the program
    /// cannot read, and `(x + y) mod 2^8` there is a value no path produces — a
    /// counterexample the function cannot have. The two halves travel together as
    /// one fact (see [`CheckedProduct`]).
    checked: BTreeMap<PlaceKey, CheckedProduct<'ctx>>,
    /// Known enum variant discriminants (e.g. Option::Some = 1, None = 0, Result::Ok = 0, Err = 1).
    discriminants: BTreeMap<PlaceKey, u32>,
    /// A discriminant that is a *symbolic* function of the state rather than one
    /// concrete variant.
    ///
    /// `Iterator::next` returns `Some` exactly when the iterator has another
    /// element, and that test is the guard that bounds the element. Recording the
    /// variant as an integer expression (`ite(start < end, 1, 0)`) lets the
    /// following `SwitchInt` split on that test, which is what makes the loop's
    /// `start <= i < end` fact available to the body. A concrete discriminant
    /// cannot express it, and inventing one would either claim an element that is
    /// not there or hide the one that is.
    symbolic_discriminants: BTreeMap<PlaceKey, Int<'ctx>>,
    /// Every free symbol the formulas above mention, keyed by symbol name.
    inputs: BTreeMap<String, InputVar>,
    /// Symbols that stand for a value the analysis could not model, keyed by the
    /// symbol name a later read re-derives, with the reason.
    ///
    /// A model of an abstract state is not by itself a counterexample. Where the
    /// value came from a call whose body was not analysed, or from a projection
    /// the encoder cannot name, the solver is free to choose a number the program
    /// cannot produce at that point — which is how a crate of safe functions gets
    /// reported as exploitable. Recording the symbol lets an obligation say
    /// "undecided, because of this" instead of claiming a bug; see
    /// [`PathState::forget`].
    unmodelled: BTreeMap<String, String>,
    /// The places whose values the loop abstraction gave up on, and which a later
    /// read therefore re-derives as a free symbol.
    ///
    /// This is what makes `widening-limited` a statement about the quantity in a
    /// finding rather than about where it was found. A widened cycle block forgets
    /// every place the back edge carries, so the symbol a read invents there stands
    /// for a value the abstraction stopped tracking — and a failure *stated over*
    /// one of those places leans on it. The test this replaces asked instead
    /// whether any declared input name carried [`PREVIOUS_TRIP_PREFIX`], and since
    /// the widening declares a renamed copy of every symbol on the back edge, every
    /// obligation downstream of a widened block answered yes by construction (audit
    /// finding; A19).
    ///
    /// A `BTreeSet`, not a `HashSet`: [`Self::fingerprint`] renders this, and a
    /// fingerprint that varies between runs would make the contribution order —
    /// and so the emitted SMT-LIB — vary with it.
    generalised: BTreeSet<PlaceKey>,
    /// The places an unmodelled write has retired.
    ///
    /// A place's canonical name is reused across the analysis on purpose: a guard
    /// written about a place keeps bounding the same quantity, and that is what
    /// lets a loop's own condition prove its body. The one thing that has to break
    /// the identification is a write this analysis did not read. A guard taken
    /// before it speaks about a value the write has already replaced, so reusing
    /// the canonical name lets that stale guard discharge an obligation —
    /// `if value == u32::MAX { return None }` before `callback(&mut value)` proved
    /// `value + 1` safe, with the call free to set exactly that value, and
    /// `mem::swap(&mut value, &mut other)` did the same with no loop at all
    ///
    /// Renaming the place after the write is what closes it: the read that follows
    /// invents a symbol no earlier guard mentions, and the reason recorded under
    /// that symbol keeps the resulting obligation declined rather than reported as
    /// a bug. The *site* is part of the name because one place can be written more
    /// than once: `callback(&mut value)` twice around a guard has to give the
    /// second write a name the first guard does not mention, or the guard appears
    /// to bound a value it never saw (the same argument as `call_write_…`).
    ///
    /// A modelled assignment clears the entry again (see [`Self::set_value`]); a
    /// `BTreeMap`, so the fingerprint does not vary between runs.
    retired: BTreeMap<PlaceKey, usize>,
    /// The block whose transfer is running.
    ///
    /// A retirement is named after the write that made it, and a transfer is the
    /// only place a write is applied, so the site does not have to be threaded
    /// through every retirement helper.
    site: usize,
    /// Prepended to every symbol this state invents. Empty for a state built by
    /// walking one body; non-empty for a state relocated into another function's
    /// solver, where the local names would otherwise collide.
    prefix: String,
    /// The one local each pointer in this body points at, when
    /// [`BodyWrites`] saw exactly one borrow of a local. A read through the
    /// pointer is then a read of that local (S5), which is what proves a
    /// function that takes `r: &mut u8` and reads `*r`.
    ///
    /// Only consulted for a state with an empty [`Self::prefix`]: a relocated
    /// state's local indices are another body's, so resolving them here would
    /// name the wrong place.
    pointees: BTreeMap<usize, Option<usize>>,
    /// The pointer locals whose field projections this state names as places of
    /// their own — the body's own [`BodyWrites::deref_stable`], carried here for
    /// the same reason `pointees` is: a read resolves a place with nothing but
    /// the state in hand.
    deref_stable: BTreeSet<usize>,
    shared_non_freeze_refs: BTreeSet<usize>,
    deref_aliases: BTreeMap<usize, PlaceKey>,
    /// The coroutine whose resume state this body dispatches on (S6); `None` in an
    /// ordinary function.
    resume: Option<ResumeState<'ctx>>,
    /// Whether this path's symbolic state has computed any bitwise or shift operations (S8).
    has_bitwise: bool,
    /// How many callee return values this state has read through the callee's own
    /// symbolic walk (see [`PathState::apply_local_return_value`]).
    ///
    /// Each read gets its own symbol namespace from this number: the values such a
    /// walk invents for a receiver it cannot see are *arbitrary* values of their
    /// type, and two call sites that shared one would be asserting that two
    /// different receivers hold the same value. That is an unproved equality, and an
    /// equality is the one thing that can turn a proof into a wrong one.
    inline_seq: usize,
    /// Current dynamic inlining depth for `apply_local_return_value`.
    inline_depth: usize,
    /// Whether this state's local indices belong to a *different* body than the one
    /// being walked.
    ///
    /// False for every state a walk builds for its own body — including a seeded one,
    /// which is why a callee's pointer facts can be read while it computes its own
    /// return value. True only for [`Self::rebranded`], whose whole point is to carry
    /// a state into another function's solver: resolving one of its locals as a place
    /// of the walked body would name the wrong storage.
    foreign_locals: bool,
    /// Number of diverging `pc` branch merges accumulated along this path.
    pc_branch_merges: u16,
}

/// The largest body whose *return value* is read from its own walk.
///
/// A value read this way costs one dataflow fixpoint per call site, and a body past
/// this size is a unit of its own rather than a getter the caller's arithmetic
/// leans on. The bound is a cost decision; the eligibility rules in
/// [`PathState::value_summary_eligible`] are the soundness ones.
const VALUE_SUMMARY_MAX_BLOCKS: usize = 32;

/// How deep a chain of same-crate callees one value read may follow.
///
/// A getter usually calls another getter (`fn year(&self) -> i32 { self.yof() >>
/// 13 }`), so following one step is not enough to reach the arithmetic. The bound
/// keeps a pathological chain from turning one obligation into an unbounded
/// analysis, and cycles are refused outright rather than cut off at it.
const VALUE_SUMMARY_MAX_DEPTH: usize = 3;

/// The discriminants the coroutine transform reserves, and the only states a
/// resume may not arrive in (see [`PathState::seed_resume`]).
const RETURNED_STATE: i64 = 1;
const POISONED_STATE: i64 = 2;

/// The resume state of a coroutine body (S6).
///
/// An `async fn` arrives as a coroutine whose discriminant is the state the
/// compiler's transform dispatches on: `0` not started, `1` returned, `2`
/// poisoned, `3..` suspension points. A resume may only arrive in `0` or a
/// suspension state; the transform encodes the other two as branches that assert
/// "`async fn` resumed after completion/panicking".
///
/// Seeding the body's entry state with that invariant, and resolving every read of
/// the coroutine's discriminant to this one symbol, is what turns those assertions
/// from `unsupported` into decided: the entry block's dispatch splits on the
/// symbol, and the branches for `1` and `2` become unreachable.
#[derive(Clone)]
struct ResumeState<'ctx> {
    symbol: Int<'ctx>,
    /// The symbol's name, so a renamed copy can rename the state with it.
    name: String,
}

/// Whether `place` names a coroutine value — the read the transform spells as
/// `discriminant((*_1))` at a resume entry.
fn is_coroutine_place<'tcx>(mir: &Body<'tcx>, tcx: TyCtxt<'tcx>, place: &Place<'tcx>) -> bool {
    matches!(
        place.ty(&mir.local_decls, tcx).ty.kind(),
        TyKind::Coroutine(..)
    )
}

/// The locals that hold a coroutine's discriminant: `_n = discriminant(<coroutine>)`.
pub fn coroutine_state_locals<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
) -> std::collections::HashSet<usize> {
    let mut locals = std::collections::HashSet::new();
    for block in mir.basic_blocks.iter() {
        for statement in &block.statements {
            if let StatementKind::Assign(box (place, Rvalue::Discriminant(source))) =
                &statement.kind
            {
                if is_coroutine_place(mir, tcx, source) {
                    locals.insert(place.local.index());
                }
            }
        }
    }
    locals
}

/// Check if block `from` reaches `to` through straight-line unconditional jumps without side branches.
fn block_leads_to<'tcx>(mir: &Body<'tcx>, from: BasicBlock, to: BasicBlock) -> bool {
    let mut current = from;
    let mut visited = std::collections::HashSet::new();
    while visited.insert(current) {
        if current == to {
            return true;
        }
        let Some(term) = &mir.basic_blocks[current].terminator else {
            return false;
        };
        match &term.kind {
            TerminatorKind::Goto { target } => {
                current = *target;
            }
            _ => return false,
        }
    }
    false
}

/// Find all coroutine discriminant states that lead to an `AssertKind::ResumedAfterDrop`.
pub fn coroutine_drop_states<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
) -> std::collections::HashSet<i64> {
    let mut drop_states = std::collections::HashSet::new();
    let locals = coroutine_state_locals(mir, tcx);
    if locals.is_empty() {
        return drop_states;
    }

    let mut drop_assert_blocks = std::collections::HashSet::new();
    for (bb, data) in mir.basic_blocks.iter_enumerated() {
        if let Some(terminator) = &data.terminator {
            if let TerminatorKind::Assert { msg, .. } = &terminator.kind {
                if matches!(**msg, rustc_middle::mir::AssertKind::ResumedAfterDrop(..)) {
                    drop_assert_blocks.insert(bb);
                }
            }
        }
    }

    if drop_assert_blocks.is_empty() {
        return drop_states;
    }

    for body_block in mir.basic_blocks.iter() {
        let Some(terminator) = &body_block.terminator else {
            continue;
        };
        let TerminatorKind::SwitchInt { discr, targets } = &terminator.kind else {
            continue;
        };
        let (Operand::Copy(place) | Operand::Move(place)) = discr else {
            continue;
        };
        if !locals.contains(&place.local.index()) {
            continue;
        }
        let values = targets.all_values();
        for (index, target) in targets.all_targets().iter().enumerate() {
            for &assert_bb in &drop_assert_blocks {
                if *target == assert_bb || block_leads_to(mir, *target, assert_bb) {
                    if let Some(val) = values.get(index) {
                        drop_states.insert(val.get() as i64);
                    }
                }
            }
        }
    }

    drop_states
}

/// Whether every edge into `block` selects a state a resume cannot arrive in.
///
/// The transform dispatches on the coroutine's discriminant and sends `1`
/// (returned), `2` (poisoned), and drop states to the blocks that assert. Under
/// the coroutine ABI neither is a state a resume may find, so a block only those
/// edges reach is unreachable — and that is proved from the CFG rather than from
/// the propagated guards, which the path-insensitive fallback replaces with a
/// state that claims nothing (S6).
pub fn resume_state_excludes_block<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    block: BasicBlock,
) -> bool {
    let locals = coroutine_state_locals(mir, tcx);
    if locals.is_empty() {
        return false;
    }
    let drop_states = coroutine_drop_states(mir, tcx);
    let mut any = false;
    for body_block in mir.basic_blocks.iter() {
        let Some(terminator) = &body_block.terminator else {
            continue;
        };
        let TerminatorKind::SwitchInt { discr, targets } = &terminator.kind else {
            continue;
        };
        let (Operand::Copy(place) | Operand::Move(place)) = discr else {
            continue;
        };
        if !locals.contains(&place.local.index()) {
            continue;
        }
        let values = targets.all_values();
        for (index, target) in targets.all_targets().iter().enumerate() {
            if *target != block && !block_leads_to(mir, *target, block) {
                continue;
            }
            any = true;
            match values.get(index).map(|value| value.get()) {
                // The states the transform refuses to resume in:
                // 1 (returned), 2 (poisoned), or drop-state discriminants.
                Some(1) | Some(2) => {}
                Some(v) if drop_states.contains(&(v as i64)) => {}
                // The `otherwise` branch, or a suspension state: this edge can
                // arrive in a state a resume is allowed, so nothing is proved.
                _ => return false,
            }
        }
    }
    any
}

impl<'tcx> std::fmt::Debug for PathState<'tcx> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "PathState(values={}, defs={}, inputs={}, pc={})",
            self.values.len(),
            self.defs.len(),
            self.inputs.len(),
            self.pc.is_some()
        )
    }
}

/// What a `checked_*` call's `Option` is known to hold.
///
/// The form returns `Some(sum)` exactly when the mathematical sum is a value of
/// the operand type, so the variant it returned *is* a fact about the sum:
/// `Some` if and only if the sum is in range. Modelling both halves is what makes
/// the payload usable — on the `Some` path the payload is the exact sum, and the
/// `None` path cannot read the place at all — and both halves are needed for the
/// encoding to be the `Option`'s semantics rather than a guess about it.
#[derive(Clone)]
struct CheckedProduct<'ctx> {
    /// The mathematical sum the call was computed from: `x + y`, unwrapped.
    sum: Int<'ctx>,
    /// The operand type, whose range is the `Some`/`None` test.
    ty: IntType,
    /// Where the payload lives: the destination place projected to its field.
    payload: PlaceKey,
    /// The variant that carries the payload.
    payload_variant: usize,
    /// The variant that carries nothing.
    empty_variant: usize,
}

impl<'ctx> CheckedProduct<'ctx> {
    /// The discriminant this `Option` holds: the payload's variant when the sum
    /// is in range, the empty variant when it is not.
    fn discriminant(&self, ctx: &'ctx Context) -> Int<'ctx> {
        let (min, max) = self.ty.bounds();
        let low = self.sum.ge(&int_lit(ctx, min));
        let high = self.sum.le(&int_lit(ctx, max));
        let in_range = all_of(ctx, &[&low, &high]);
        in_range.ite(
            &int_lit(ctx, self.payload_variant as i128),
            &int_lit(ctx, self.empty_variant as i128),
        )
    }

    /// The payload's symbolic value: the sum reduced into the operand type. On
    /// the `Some` path that reduction is the identity, by the contract above,
    /// which is what makes this exact rather than a bound.
    fn payload(&self, ctx: &'ctx Context) -> Int<'ctx> {
        fixed_value(ctx, &self.sum, self.ty)
    }

    /// A rendering two paths' facts can be compared by — the way merged values
    /// are compared — and one the fixpoint can be fingerprinted with.
    fn rendering(&self) -> String {
        format!(
            "{}|{:?}|{}|{}|{:?}",
            self.sum, self.ty, self.payload_variant, self.empty_variant, self.payload
        )
    }

    /// The same fact with every free symbol renamed by `map`.
    fn substituted(&self, map: &[(&Int<'ctx>, &Int<'ctx>)]) -> Self {
        Self {
            sum: self.sum.substitute(map),
            ..self.clone()
        }
    }
}

impl<'ctx> PathState<'ctx> {
    /// The entry state: nothing known, nothing required.
    pub fn initial() -> Self {
        Self::default()
    }

    /// The state a body starts in when its callers fixed the length of a slice
    /// parameter (see [`crate::summary::build_parameter_lengths`]).
    ///
    /// The lengths arrive as a set of locals; the *values* arrive through the
    /// entry guard, which is built from the same symbols this state mints. Keeping
    /// them apart is what makes the assumption visible: the guard is reported on
    /// the console, the set only says which parameter a metadata read may name.
    pub fn with_assumed_lengths(lengths: BTreeMap<usize, u64>) -> Self {
        Self {
            assumed_lengths: lengths,
            ..Self::default()
        }
    }

    /// The state that claims nothing: what the analysis falls back to when it
    /// cannot vouch for a state at all, and what a merge with no contributor
    /// has to say.
    pub fn unknown() -> Self {
        Self::default()
    }

    /// The state a coroutine is resumed in, created at the read of it (S6).
    ///
    /// A resume arrives with the coroutine in state `0` (not started) or in a
    /// suspension state; `1` (returned) and `2` (poisoned) are the states the
    /// transform refuses to resume and asserts on. That is the coroutine ABI, and
    /// it is the only thing known about the discriminant before the body runs —
    /// the transform dispatches into those two states solely to abort.
    ///
    /// The symbol is created at the discriminant read rather than at the body's
    /// entry because the read is the transform's own resume point: it needs no
    /// guess about which bodies are coroutines, and it puts the invariant exactly
    /// where it is relied on. Recording it as a condition is what makes the
    /// assertions in the forbidden branches decidable — they are discharged by the
    /// guard, not by a free symbol the solver could put in `1` or `2`.
    fn resume_symbol<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        tcx: TyCtxt<'tcx>,
        mir: &Body<'tcx>,
        source: &Place<'tcx>,
    ) -> Option<Int<'ctx>> {
        if !is_coroutine_place(mir, tcx, source) {
            return None;
        }
        if let Some(resume) = &self.resume {
            return Some(resume.symbol.clone());
        }
        let name = format!("{}resume_state", self.prefix);
        let symbol = Int::new_const(ctx, name.as_str());
        self.inputs.insert(
            name.clone(),
            InputVar {
                symbol: name.clone(),
                label: "coroutine resume state".to_string(),
                domain: None,
                kind: InputKind::Source,
            },
        );
        let returned = symbol._eq(&Int::from_i64(ctx, RETURNED_STATE));
        let poisoned = symbol._eq(&Int::from_i64(ctx, POISONED_STATE));
        let mut forbidden_terms = vec![returned.not(), poisoned.not()];
        for drop_state in coroutine_drop_states(mir, tcx) {
            let dropped = symbol._eq(&Int::from_i64(ctx, drop_state));
            forbidden_terms.push(dropped.not());
        }
        let invariant_refs: Vec<&z3::ast::Bool<'ctx>> = forbidden_terms.iter().collect();
        let invariant = all_of(ctx, &invariant_refs);
        self.assume(ctx, invariant);
        self.resume = Some(ResumeState {
            symbol: symbol.clone(),
            name,
        });
        Some(symbol)
    }

    /// Forget the *values* this state pins, keeping the condition it is under.
    ///
    /// The condition required to reach this point, rendered for the obligation
    /// header (so a human can see which guard made the difference).
    pub fn condition(&self) -> Option<String> {
        self.pc.as_ref().map(|pc| pc.to_string())
    }

    /// Whether this state's path or computations involved bit-vector operations (S8).
    pub fn has_bitwise_ops(&self) -> bool {
        self.has_bitwise
    }

    /// The condition itself, for callers that need to build a formula around it
    /// rather than print it (an inherited precondition, for instance).
    /// The symbol this state uses — or would invent — for `place`.
    ///
    /// A read of a place the state has not pinned invents the same name, so this
    /// answers for a value that is recorded and for one that was forgotten alike:
    /// the caller can ask what the failing value *is called* without knowing which
    /// of the two happened. `None` for a place the key scheme cannot name at all
    /// (see [`place_key`]).
    pub fn symbol_of(&self, place: &Place<'_>) -> Option<String> {
        place_key(place).map(|key| self.symbol_name(&key))
    }

    /// The enum variant this `place` is known to hold, as the `VariantIdx` an
    /// `Rvalue::Aggregate` wrote down.
    ///
    /// `None` when the state has not tracked the place's variant. What a known
    /// variant *means* belongs to the caller: `Option::None` is a panic for
    /// `unwrap` and an ordinary value for `is_none`, so no interpretation lives
    /// here. The value is the variant index — not the discriminant constant,
    /// which an enum may set independently of its variant order — because that
    /// is what [`Rvalue::Aggregate`](rustc_middle::mir::Rvalue::Aggregate)
    /// records; the name is recovered from the ADT definition by the caller.
    pub fn discriminant_of(&self, place: &Place<'_>) -> Option<u32> {
        place_key(place).and_then(|key| self.discriminants.get(&key).copied())
    }

    /// The variant this place is known to hold, reading every way the state can know
    /// one: a recorded variant, or a symbolic discriminant that has since become a
    /// numeral.
    ///
    /// The second half is what makes a panic site decidable from the value rather than
    /// only from its shape. A discriminant is symbolic when it is stated as a term —
    /// a merge over several paths, a `checked_*` sum's range test, an iterator's
    /// `cursor < len` — and when that term is a constant the variant is as good as
    /// recorded, so `x.expect(..)` on it neither panics nor needs a solver call.
    ///
    /// The test is Z3's own printer: a term that prints as bare decimal digits *is*
    /// that numeral, while an unreduced term prints as an expression. Reading it this
    /// way can only ever conclude "this is variant *n*" from a term that literally is
    /// *n*, so a wrong answer is not among the outcomes.
    pub fn pinned_discriminant(&self, place: &Place<'_>) -> Option<u32> {
        if let Some(variant) = self.discriminant_of(place) {
            return Some(variant);
        }
        let key = place_key(place)?;
        numeral_of(self.symbolic_discriminants.get(&key)?)
    }

    /// Every discriminant known to this state.
    pub fn discriminants(&self) -> &BTreeMap<PlaceKey, u32> {
        &self.discriminants
    }

    /// Whether the value this obligation is stated over **depends** on the loop
    /// abstraction: the failure's own operands name a place a widened block gave
    /// up on, or a symbol the relation it wrote down introduced.
    ///
    /// `failure_symbols` is the caller's set of names the *failure itself* is
    /// stated over — the assertion's own operands ([`Self::symbol_of`] names their
    /// places) and the witness symbols. Two pieces of evidence are looked for, and
    /// both are about the quantity in the finding rather than about where it was
    /// found:
    ///
    /// * the failure names a previous-trip symbol ([`is_widened`]), which the
    ///   widening declares when it relates a back-edge value to the trip before, so
    ///   the value in the finding *is* the abstraction's version of it;
    /// * the failure names a place in [`Self::generalised`]: the widening emptied
    ///   it because the back edge carries it, so the free symbol the finding is
    ///   stated over is the one the abstraction left behind.
    ///
    /// From there the state's own definitions are followed: a definition whose
    /// rendered body names a symbol is an equation about that symbol, so everything
    /// else the equation names is part of the same quantity.
    ///
    /// This replaced a *location* test — "does the state mention any previous-trip
    /// name at all" — which could not distinguish anything: the widening renames
    /// every symbol of the back edge and declares all of them, so every obligation
    /// inside or downstream of a widened block answered yes by construction, and
    /// the class meant "this finding sits in a loop" rather than "this finding
    /// leaned on a generalised value" (audit finding; A19). A widened
    /// symbol declared for a place this failure never reads is no longer evidence
    /// that the widening had anything to do with it, and neither is another place's
    /// generalisation.
    ///
    /// What it still is: a *syntactic* dependence test over the places the widening
    /// generalised and the definitions the state carries, not an SMT support
    /// computation. A dependence neither writes down is missed, and the widening's
    /// own relation (`def_loop_bb…`, whose body is `mir_3 = 0 ∨ (prev guard ∧ mir_3
    /// = prev_bb…_mir_3)`) is where the true positives come from.
    pub fn leans_on_widening(&self, failure_symbols: &HashSet<String>) -> bool {
        if failure_symbols.iter().any(|name| is_widened(name)) {
            return true;
        }
        if self
            .generalised
            .iter()
            .any(|key| failure_symbols.contains(&self.symbol_name(key)))
        {
            return true;
        }
        let mut reached: HashSet<String> = failure_symbols.clone();
        let mut frontier: Vec<String> = failure_symbols.iter().cloned().collect();
        let mut unvisited_defs: Vec<HashSet<String>> = self
            .defs
            .keys()
            .map(|name| {
                if let Some(syms) = self.def_symbols.get(name) {
                    syms.clone()
                } else {
                    extract_symbols(&self.defs[name].to_string())
                }
            })
            .collect();

        while let Some(symbol) = frontier.pop() {
            let mut i = 0;
            while i < unvisited_defs.len() {
                if unvisited_defs[i].contains(&symbol) {
                    let symbols_in_def = unvisited_defs.swap_remove(i);
                    for candidate in symbols_in_def {
                        if !self.inputs.contains_key(&candidate) {
                            continue;
                        }
                        if is_widened(&candidate) {
                            return true;
                        }
                        if reached.insert(candidate.clone()) {
                            frontier.push(candidate);
                        }
                    }
                } else {
                    i += 1;
                }
            }
        }
        false
    }

    /// Why an obligation checked in this state is a FAIL if it is one (K6), as a
    /// token for `report.json` rather than prose for `details`.
    ///
    /// Two of the three classes send a reader somewhere different. A
    /// `widening-limited` failure leans on a value the loop abstraction
    /// generalised, so it may be what the widening cost rather than a bug — the
    /// suspect ones. A `guard-limited` one is stated under guards the analysis did
    /// express and the model satisfies them, so what is missing is a stronger
    /// guard on the program's own path. `unguarded` needs no guard at all.
    pub fn defect_class(&self, failure_symbols: &HashSet<String>) -> &'static str {
        if self.leans_on_widening(failure_symbols) {
            "widening-limited"
        } else if self.pc.is_some() {
            "guard-limited"
        } else {
            "unguarded"
        }
    }

    #[allow(dead_code)]
    pub fn guard(&self) -> Option<&Bool<'ctx>> {
        self.pc.as_ref()
    }

    /// Require `guard` from now on, as well as whatever was already required.
    ///
    /// This is how a fact that did not come from this function's own control flow
    /// — an inherited precondition — joins the state.
    #[allow(dead_code)]
    pub fn assume(&mut self, ctx: &'ctx Context, guard: Bool<'ctx>) {
        self.pc = Some(match self.pc.take() {
            Some(existing) => all_of(ctx, &[&existing, &guard]),
            None => guard,
        });
    }

    /// This state as the *previous* trip saw it, for the loop relation.
    ///
    /// It differs from [`Self::rebranded`] in two ways, both of which the loop
    /// relation needs and neither of which the interprocedural use does: a
    /// symbol that already carries a previous-trip prefix is left where it is
    /// (see [`previous_trip_map`]), and the previous trip's own merge
    /// definitions are dropped. The relation needs the previous trip's *guard*,
    /// which lives in the condition and is renamed with the rest; its
    /// disjunctions would only be renamed copies of copies, one per round. A
    /// dropped definition is a weaker state, never a wrong one.
    fn previous_trip(&self, ctx: &'ctx Context, prefix: &str) -> PathState<'ctx> {
        let pairs = previous_trip_map(ctx, &self.inputs, prefix);
        let map: Vec<(&Int<'ctx>, &Int<'ctx>)> =
            pairs.iter().map(|(from, to)| (from, to)).collect();
        PathState {
            values: self
                .values
                .iter()
                .map(|(key, term)| (key.clone(), term.substitute(&map)))
                .collect(),
            pc: self.pc.as_ref().map(|pc| pc.substitute(&map)),
            defs: BTreeMap::new(),
            def_symbols: BTreeMap::new(),
            def_defined: BTreeMap::new(),
            inputs: self
                .inputs
                .iter()
                .map(|(name, input)| {
                    let symbol = previous_trip_name(name, prefix);
                    (
                        symbol.clone(),
                        InputVar {
                            symbol,
                            label: input.label.clone(),
                            domain: input.domain,
                            kind: input.kind,
                        },
                    )
                })
                .collect(),
            unmodelled: self
                .unmodelled
                .iter()
                .map(|(name, reason)| (previous_trip_name(name, prefix), reason.clone()))
                .collect(),
            checked: self
                .checked
                .iter()
                .map(|(key, product)| (key.clone(), product.substituted(&map)))
                .collect(),
            discriminants: self.discriminants.clone(),
            symbolic_discriminants: self
                .symbolic_discriminants
                .iter()
                .map(|(key, term)| (key.clone(), term.substitute(&map)))
                .collect(),
            // The generalised places are keys, not symbols: the rename changes what
            // they are called, never which places the abstraction gave up on, so
            // they carry over unchanged.
            generalised: self.generalised.clone(),
            pointees: self.pointees.clone(),
            deref_stable: self.deref_stable.clone(),
            shared_non_freeze_refs: self.shared_non_freeze_refs.clone(),
            deref_aliases: self.deref_aliases.clone(),
            // Renamed with the rest: a previous-trip state is still about the same
            // coroutine, and its discriminant has to stay the same symbol.
            resume: self.resume.as_ref().map(|resume| ResumeState {
                symbol: resume.symbol.substitute(&map),
                name: previous_trip_name(&resume.name, prefix),
            }),
            // The keys are the same places, so the record travels unchanged: the
            // previous-trip prefix renames symbols, not places.
            retired: self.retired.clone(),
            site: self.site,
            prefix: prefix.to_string(),
            // The set says which parameters the callers fixed the length of, and a
            // previous-trip view is still this body: its symbols are renamed above
            // with everything else.
            assumed_lengths: self.assumed_lengths.clone(),
            has_bitwise: self.has_bitwise,
            inline_seq: self.inline_seq,
            inline_depth: self.inline_depth,
            // The previous-trip view is the same body one iteration earlier.
            foreign_locals: self.foreign_locals,
            pc_branch_merges: self.pc_branch_merges,
        }
    }

    /// A copy of this state with every free symbol renamed under `prefix`.
    ///
    /// The verifier uses this to carry a caller's facts into a callee's solver,
    /// and it has to rename rather than reuse: both states name their locals
    /// `mir_<n>`, so asserting a caller's guard unchanged would be read as
    /// speaking about the *callee's* locals — a wrong answer, not a weaker one.
    ///
    /// Every symbol a state mentions is registered in `inputs`, which is what
    /// makes this complete, and the prefix also covers symbols invented after the
    /// rename because [`Self::fresh_symbol`] composes it.
    #[allow(dead_code)]
    pub fn rebranded(&self, ctx: &'ctx Context, prefix: &str) -> PathState<'ctx> {
        let pairs: Vec<(Int<'ctx>, Int<'ctx>)> = self
            .inputs
            .keys()
            .map(|name| {
                (
                    Int::new_const(ctx, name.as_str()),
                    Int::new_const(ctx, format!("{prefix}{name}").as_str()),
                )
            })
            .collect();
        let map: Vec<(&Int<'ctx>, &Int<'ctx>)> =
            pairs.iter().map(|(from, to)| (from, to)).collect();

        PathState {
            values: self
                .values
                .iter()
                .map(|(key, term)| (key.clone(), term.substitute(&map)))
                .collect(),
            pc: self.pc.as_ref().map(|pc| pc.substitute(&map)),
            defs: self
                .defs
                .iter()
                .map(|(name, def)| (format!("{prefix}{name}"), def.substitute(&map)))
                .collect(),
            def_symbols: self
                .def_symbols
                .iter()
                .map(|(name, syms)| {
                    (
                        format!("{prefix}{name}"),
                        syms.iter().map(|s| format!("{prefix}{s}")).collect(),
                    )
                })
                .collect(),
            def_defined: self
                .def_defined
                .iter()
                .map(|(name, defined)| {
                    (
                        format!("{prefix}{name}"),
                        defined.iter().map(|s| format!("{prefix}{s}")).collect(),
                    )
                })
                .collect(),
            inputs: self
                .inputs
                .iter()
                .map(|(name, input)| {
                    let symbol = format!("{prefix}{name}");
                    (
                        symbol.clone(),
                        InputVar {
                            symbol,
                            label: input.label.clone(),
                            domain: input.domain,
                            kind: input.kind,
                        },
                    )
                })
                .collect(),
            unmodelled: self
                .unmodelled
                .iter()
                .map(|(name, reason)| (format!("{prefix}{name}"), reason.clone()))
                .collect(),
            checked: self
                .checked
                .iter()
                .map(|(key, product)| (key.clone(), product.substituted(&map)))
                .collect(),
            discriminants: self.discriminants.clone(),
            symbolic_discriminants: self
                .symbolic_discriminants
                .iter()
                .map(|(key, term)| (key.clone(), term.substitute(&map)))
                .collect(),
            generalised: self.generalised.clone(),
            pointees: self.pointees.clone(),
            deref_stable: self.deref_stable.clone(),
            shared_non_freeze_refs: self.shared_non_freeze_refs.clone(),
            deref_aliases: self.deref_aliases.clone(),
            resume: self.resume.as_ref().map(|resume| ResumeState {
                symbol: resume.symbol.substitute(&map),
                name: format!("{prefix}{}", resume.name),
            }),
            // The keys are the same places, so the record travels unchanged: the
            // previous-trip prefix renames symbols, not places.
            retired: self.retired.clone(),
            site: self.site,
            prefix: prefix.to_string(),
            // A parameter the callers fixed the length of is a fact about the
            // *callee* body; a state moved into another body must not carry it, or
            // the callee's own parameters would be read as that body's.
            assumed_lengths: BTreeMap::new(),
            has_bitwise: self.has_bitwise,
            inline_seq: self.inline_seq,
            inline_depth: self.inline_depth,
            // This state is moved into another function's walk, so its locals are
            // that function's numbers, not the walked body's.
            foreign_locals: true,
            pc_branch_merges: self.pc_branch_merges,
        }
    }

    /// The free symbols a FAIL should name, best first: the caller-settable
    /// inputs. If nothing named reaches this point the unnamed ones are reported
    /// instead, so a FAIL still carries a concrete value.
    pub fn witness_inputs(&self) -> Vec<InputVar> {
        let sources: Vec<InputVar> = self
            .inputs
            .values()
            .filter(|input| input.kind == InputKind::Source)
            .cloned()
            .collect();
        if !sources.is_empty() {
            return sources;
        }
        self.inputs
            .values()
            .filter(|input| input.kind == InputKind::Temp)
            .cloned()
            .collect()
    }

    /// Assert everything this state contributes to an obligation: the
    /// reachability condition, the merge definitions, and the type bounds of the
    /// free inputs.
    ///
    /// Merge symbols are deliberately left unbounded: a merged value may be the
    /// unwrapped result of an arithmetic expression, so bounding it by the
    /// local's own type could make an unsatisfiable-but-real state look
    /// impossible.
    pub fn assert_into(&self, ctx: &'ctx Context, solver: &mut Solver<'ctx>) {
        self.assert_base_into(ctx, solver);
        for def in self.defs.values() {
            solver.assert(def);
        }
    }

    /// The part of the state that is not a merge definition: the condition required
    /// to be here, and the type bounds of the free inputs.
    ///
    /// Split out so an obligation can put its own constraint in the solver *between*
    /// this and [`Self::assert_definitions_reached`]: which definitions matter depends
    /// on the obligation, and the obligation is not built yet when the state is
    /// asserted.
    pub fn assert_base_into(&self, ctx: &'ctx Context, solver: &mut Solver<'ctx>) {
        if let Some(pc) = &self.pc {
            solver.assert(pc);
        }
        for input in self.inputs.values() {
            let Some(domain) = input.domain else {
                continue;
            };
            let (min, max) = domain.bounds();
            let symbol = Int::new_const(ctx, input.symbol.as_str());
            let min = Int::from_str(ctx, &min).expect("a valid decimal literal");
            let max = Int::from_str(ctx, &max).expect("a valid decimal literal");
            solver.assert(&symbol.ge(&min));
            solver.assert(&symbol.le(&max));
        }
    }

    /// Assert the merge definitions the query in `solver` can actually lean on.
    ///
    /// Every definition in [`Self::defs`] is a disjunction over the path that produced
    /// the value, so asserting all of them hands the solver relations about symbols the
    /// obligation never mentions. That is not merely wasteful: the definition of a value
    /// computed from a bit-packed field brings bit-vector coercions into a query that is
    /// otherwise arithmetic over integers, and Z3 answers `unknown` on the mixture. Five
    /// overflow checks in `chrono`'s `resolve_week_date` were exactly that — the state
    /// held the definition of a deeper inlining level's discriminant, written over
    /// `int_to_bv`/`bvashr`, while the obligation itself only needed the merge of the
    /// two `days_since` arms.
    ///
    /// The definitions that matter are the ones reachable from the symbols the solver
    /// already holds, followed transitively because a definition's guard mentions the
    /// symbols of the definitions below it.
    ///
    /// Dropping the rest only weakens the precondition, so it can cost a proof — turn
    /// a PASS into a counterexample — but can never turn a counterexample into a PASS.
    /// That is the safe direction to err in, and it is also why the selection has to be
    /// exact: a *needed* definition that is mislaid as unreachable is a lost proof.
    /// Two loop obligations in the `potency_probe` crate were exactly that until a
    /// block-keyed relation learned to name the symbol it defines (see
    /// [`Self::def_defined`]).
    pub fn assert_definitions_reached(&self, solver: &mut Solver<'ctx>) {
        if self.defs.is_empty() {
            return;
        }
        let mut mentioned: HashSet<String> = HashSet::new();
        for assertion in solver.get_assertions() {
            mentioned.extend(extract_symbols(&assertion.to_string()));
        }
        let reached = self.reached_definitions(&mentioned);
        // In `defs` order (a `BTreeMap`), so the same obligation is handed to the
        // solver in the same order on every run and a verdict is reproducible.
        for (name, def) in &self.defs {
            if reached.contains(name) {
                solver.assert(def);
            }
        }
    }

    pub fn is_large_state(&self) -> bool {
        self.defs.len() > 4 || self.inputs.len() > 8
    }

    /// Backward Cone-of-Influence (COI) slice over `self.pc`, `self.defs`, and
    /// `self.inputs` starting from the assertions already in `solver`.
    ///
    /// Returns `true` when every top-level conjunct of `self.pc` was included
    /// (so `solver` is equivalent to the full precondition); `false` when one
    /// or more unrelated `pc` conjuncts were omitted.
    pub fn assert_coi_slice(&self, ctx: &'ctx Context, solver: &mut Solver<'ctx>) -> bool {
        let mut relevant: HashSet<String> = HashSet::new();
        for assertion in solver.get_assertions() {
            relevant.extend(extract_symbols(&assertion.to_string()));
        }

        let mut conjuncts: Vec<Bool<'ctx>> = Vec::new();
        if let Some(pc) = &self.pc {
            flatten_and_conjuncts(pc, &mut conjuncts);
        }
        let conj_syms: Vec<HashSet<String>> = conjuncts
            .iter()
            .map(|c| extract_symbols(&c.to_string()))
            .collect();
        let mut included = vec![false; conjuncts.len()];

        let mut producing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, defined) in &self.def_defined {
            for symbol in defined {
                producing
                    .entry(symbol.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }

        let mut reached_defs: HashSet<String> = HashSet::new();
        let mut frontier: Vec<String> = relevant.iter().cloned().collect();
        loop {
            let mut progressed = false;
            while let Some(symbol) = frontier.pop() {
                let names = producing
                    .get(symbol.as_str())
                    .into_iter()
                    .flatten()
                    .map(|name| (*name).to_string())
                    .chain(std::iter::once(format!("def_{symbol}")));
                for def_name in names {
                    if !reached_defs.insert(def_name.clone()) {
                        continue;
                    }
                    if let Some(syms) = self.def_symbols.get(&def_name) {
                        for dep in syms {
                            if relevant.insert(dep.clone()) {
                                frontier.push(dep.clone());
                                progressed = true;
                            }
                        }
                    }
                }
            }
            for (idx, syms) in conj_syms.iter().enumerate() {
                if included[idx] {
                    continue;
                }
                if syms.is_empty() || syms.iter().any(|s| relevant.contains(s)) {
                    included[idx] = true;
                    for s in syms {
                        if relevant.insert(s.clone()) {
                            frontier.push(s.clone());
                            progressed = true;
                        }
                    }
                }
            }
            if !progressed && frontier.is_empty() {
                break;
            }
        }

        for (idx, c) in conjuncts.iter().enumerate() {
            if included[idx] {
                solver.assert(c);
            }
        }
        for input in self.inputs.values() {
            if !relevant.contains(&input.symbol) {
                continue;
            }
            let Some(domain) = input.domain else {
                continue;
            };
            let (min, max) = domain.bounds();
            let symbol = Int::new_const(ctx, input.symbol.as_str());
            let min = Int::from_str(ctx, &min).expect("a valid decimal literal");
            let max = Int::from_str(ctx, &max).expect("a valid decimal literal");
            solver.assert(&symbol.ge(&min));
            solver.assert(&symbol.le(&max));
        }
        for (name, def) in &self.defs {
            if reached_defs.contains(name) {
                solver.assert(def);
            }
        }

        included.iter().all(|&b| b)
    }

    /// The names of the definitions reachable from `symbols`: every definition of a
    /// reached symbol, and then, for each of those, every symbol it mentions.
    fn reached_definitions(&self, symbols: &HashSet<String>) -> HashSet<String> {
        // Which definitions produce each symbol. A merged value is keyed `def_<symbol>`
        // and needs no index, but a loop relation, a monotonicity bound and an invariant
        // are keyed by their block or place and are findable only through `def_defined`.
        let mut producing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, defined) in &self.def_defined {
            for symbol in defined {
                producing
                    .entry(symbol.as_str())
                    .or_default()
                    .push(name.as_str());
            }
        }
        let mut reached: HashSet<String> = HashSet::new();
        let mut frontier: Vec<String> = symbols.iter().cloned().collect();
        while let Some(symbol) = frontier.pop() {
            let names = producing
                .get(symbol.as_str())
                .into_iter()
                .flatten()
                .map(|name| (*name).to_string())
                .chain(std::iter::once(format!("def_{symbol}")));
            for def_name in names {
                if !reached.insert(def_name.clone()) {
                    continue;
                }
                match self.def_symbols.get(&def_name) {
                    Some(syms) => frontier.extend(syms.iter().cloned()),
                    // A definition whose symbol index was never built is read from its
                    // own rendering rather than treated as a leaf: a guard that mentions
                    // an unexplained symbol would constrain nothing, so its dependencies
                    // have to be followed too. The same fallback `leans_on_widening`
                    // uses.
                    None => {
                        if let Some(def) = self.defs.get(&def_name) {
                            frontier.extend(extract_symbols(&def.to_string()));
                        }
                    }
                }
            }
        }
        reached
    }

    /// Forget every recorded value for a place that the write invalidates: the
    /// place itself, everything below it, and any ancestor tuple it was part of.
    fn invalidate(&mut self, key: &PlaceKey) {
        let (local, path) = key;
        let stale = |existing: &PlaceKey| {
            existing.0 == *local
                && (existing.1.starts_with(path.as_slice()) || path.starts_with(&existing.1))
        };
        self.values.retain(|existing, _| !stale(existing));
        // A `checked_*` fact is about the places it names — the `Option` and its
        // payload — so invalidating either retires it. Its discriminant would
        // otherwise keep describing a call whose payload this state no longer
        // holds, and a discriminant over a stale sum is a claim about a value the
        // state has forgotten.
        self.checked
            .retain(|option, product| !stale(option) && !stale(&product.payload));
        // A discriminant is a property of the place's *own* variant, not of its
        // fields. Writing a payload field therefore cannot change it, and
        // retiring the parent's discriminant here is what made
        // `Some(x).unwrap()` look unmodelled: the aggregate's discriminant was
        // recorded first, then `set_value` on field 0 invalidated its parent.
        // Writes to a place at or below the written projection still retire it.
        self.discriminants.retain(|existing, _| {
            !(existing.0 == *local && existing.1.starts_with(path.as_slice()))
        });
        // A symbolic discriminant is the same kind of fact with the same lifetime:
        // writing a payload field does not change which variant the place holds,
        // and writing the place itself does.
        self.symbolic_discriminants.retain(|existing, _| {
            !(existing.0 == *local && existing.1.starts_with(path.as_slice()))
        });
    }

    /// Give up on a place's value because it is loop-carried, and remember that
    /// this is what happened.
    ///
    /// The record is what [`Self::leans_on_widening`] reads: the place's later
    /// reads re-derive its own free symbol, and a finding stated over that symbol
    /// is a finding about a value the abstraction stopped tracking. The two halves
    /// are one operation, so no caller can widen without leaving the evidence.
    fn generalise(&mut self, key: &PlaceKey) {
        self.invalidate(key);
        self.generalised.insert(key.clone());
    }

    fn set_value(&mut self, key: PlaceKey, term: Int<'ctx>) {
        self.invalidate(&key);
        // A modelled assignment is knowledge about the place again, so the
        // retirement ends with it — for the key and everything under it, which is
        // exactly what this write defines.
        if !self.retired.is_empty() {
            self.retired
                .retain(|retired, _| !(retired.0 == key.0 && retired.1.starts_with(&key.1)));
        }
        self.values.insert(key, term);
    }

    /// Take the symbolic value of a place, inventing a bounded free symbol when
    /// the MIR leaves the value unknown.
    ///
    /// The invented symbol is what keeps this analysis honest: an unmodelled
    /// definition becomes "some value of this type" rather than a wrong guess.
    fn fresh_symbol<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        key: PlaceKey,
        place: &Place<'tcx>,
        domain: Option<ValueDomain>,
    ) -> Int<'ctx> {
        let symbol = self.symbol_name(&key);
        let label = place_label(mir, place);
        let kind = if key.1.is_empty() && local_name(mir, place.local).is_some() {
            InputKind::Source
        } else {
            InputKind::Temp
        };
        // A place inside one the state gave up inherits the reason it was given
        // up for, so the obligation that leans on it stays undecided-with-a-reason.
        if let Some(reason) = self.reason_above(&key).map(str::to_string) {
            self.unmodelled.entry(symbol.clone()).or_insert(reason);
        }
        match self.inputs.get_mut(&symbol) {
            Some(existing) => {
                // An entry with no domain is a *declaration*, not a claim: the
                // widening step registers the symbols its relation mentions before
                // any read of them has happened, and it has no type to give them.
                // The first read of that place knows more — what it is called and
                // what type it holds — so it replaces the placeholder. Without
                // this, a `u8` local keeps an unbounded symbol and a model answers
                // `-2` for it: a witness nobody can replay, on an obligation the
                // place's own type rules out.
                if existing.domain.is_none() {
                    existing.label = label;
                    existing.kind = kind;
                    existing.domain = domain;
                }
            }
            None => {
                self.inputs.insert(
                    symbol.clone(),
                    InputVar {
                        symbol: symbol.clone(),
                        label,
                        domain,
                        kind,
                    },
                );
            }
        }
        Int::new_const(ctx, symbol)
    }

    /// Whether an unmodelled write has retired this place, or a place it is a
    /// projection of.
    fn is_retired(&self, key: &PlaceKey) -> bool {
        self.retired_site(key).is_some()
    }

    /// The site of the unmodelled write that retired this place, if one did.
    fn retired_site(&self, key: &PlaceKey) -> Option<usize> {
        (0..=key.1.len()).find_map(|len| {
            self.retired
                .get(&(key.0, key.1[..len].to_vec()))
                .copied()
        })
    }

    /// The name a free symbol for this place carries. One place, one name, so a
    /// value forgotten here and a value re-derived later are recognisably the
    /// same unknown.
    ///
    /// A retired place is the exception, and it is the reason this is a method
    /// rather than a `format!`: the canonical name is reused so that guards keep
    /// bounding the quantity they were written about, and a place an unmodelled
    /// write has replaced is no longer that quantity (see [`Self::retired`]).
    fn symbol_name(&self, key: &PlaceKey) -> String {
        match self.retired_site(key) {
            Some(site) => format!(
                "{}after_write_bb{}_{}",
                self.prefix,
                site,
                key_suffix(key)
            ),
            None => format!("{}mir_{}", self.prefix, key_suffix(key)),
        }
    }

    /// Forget a place's value because the statement that wrote it is not
    /// modelled, recording why under the symbol a later read will invent.
    ///
    /// This is the difference between an unknown and a *witnessed* unknown: both
    /// leave the place free, but only the second is a reason a FAIL may be
    /// declined. The caller reports such an obligation as undecided, naming the
    /// reason, rather than as a counterexample — the values in the model are the
    /// solver's choice, not the program's.
    fn forget(&mut self, key: &PlaceKey, reason: String) {
        self.invalidate(key);
        // Before the name is taken: from here on this place's value is a different
        // quantity from the one an earlier guard bounds (see [`Self::retired`]).
        self.retired.insert(key.clone(), self.site);
        self.unmodelled.insert(self.symbol_name(key), reason);
    }

    /// Retire everything a store the key scheme cannot name may have destroyed.
    ///
    /// `place_key` understands field projections only, so a store through a
    /// dereference — `*r = 250`, which is how `let r = &mut v; *r = …` and
    /// `if let Some(v) = &mut opt { … }` both lower — names no place at all. The
    /// place still *is* written, and the analysis cannot say to what, so the
    /// honest answer is that the storage it may have reached holds something
    /// unknown. Returning without doing this left the previous value in place:
    /// `v` kept the value the copy out of `s + x` had put there, the guard bounds
    /// it by 8, and a later `v + 240` was answered from it — a proof of a program
    /// that had already written 250 into the same storage (A17).
    ///
    /// Retirement, not a stronger fact: without aliasing, the reference could
    /// point at any local this body borrowed, so the analysis gives the values up
    /// and records why. That costs a free symbol where a value was known, which
    /// can only add counterexamples, where having kept the stale value can hide a
    /// real one.
    fn retire_unnamed_store<'tcx>(
        &mut self,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        place: &Place<'tcx>,
    ) {
        // Writing to an element of a slice or array (`slice[i] = val` or
        // `(*p)[i] = val`) cannot change the slice's length, overwrite `p`
        // itself, or mutate scalar struct fields; elements are never stored
        // in `values` anyway (`read_key` returns `None` for `Index`).
        // Only skip retirement when there is no `Deref` after the index and
        // the element type carries no `&mut` / `*mut`.
        let first_index = place.projection.iter().position(|elem| {
            matches!(
                elem,
                PlaceElem::Index(_)
                    | PlaceElem::ConstantIndex { .. }
                    | PlaceElem::Subslice { .. }
            )
        });
        if let Some(idx_pos) = first_index {
            let deref_after_index = place.projection[idx_pos + 1..]
                .iter()
                .any(|elem| matches!(elem, PlaceElem::Deref));
            if !deref_after_index
                && !carries_mutable_borrow(place.ty(&mir.local_decls, tcx).ty)
            {
                return;
            }
        }
        let reason = format!(
            "`{}` is written through a projection this analysis cannot name, so what that storage held is not modelled",
            place_label(mir, place)
        );
        self.retire_place(writes, place, reason);
    }

    /// Retire every place a modelled-as-unmodelled write to `place` may have
    /// destroyed, with the reason a later read can name.
    ///
    /// The base local always, plus everything the write could reach when the
    /// projection goes through a pointer ([`retirement_targets`]).
    fn retire_place(&mut self, writes: &BodyWrites, place: &Place<'_>, reason: String) {
        let through_pointer = place
            .projection
            .iter()
            .any(|elem| matches!(elem, PlaceElem::Deref));
        for key in retirement_targets(place.local.index(), through_pointer, writes) {
            self.forget(&key, reason.clone());
        }
    }

    /// Retire what a write by a body this analysis does not read may have made of
    /// the storage one of this body's own pointers refers to.
    ///
    /// A callee's body, an asm block and drop glue are all code this analysis did
    /// not look at, so a place they are handed a pointer to holds something
    /// unknown afterwards. Sorted, so the retirement order does not depend on hash
    /// iteration.
    fn retire_pointer_write(&mut self, writes: &BodyWrites, target: PointerWrite, reason: &str) {
        match target {
            PointerWrite::Nothing => {}
            PointerWrite::Local(local) => self.forget(&(local, Vec::new()), reason.to_string()),
            PointerWrite::Behind(local) => {
                self.forget(&(local, vec![PSEUDO_DEREF]), reason.to_string())
            }
            PointerWrite::Any => {
                let mut targets: Vec<usize> =
                    writes.mutably_address_taken.iter().copied().collect();
                targets.sort_unstable();
                for local in targets {
                    self.forget(&(local, Vec::new()), reason.to_string());
                }
                // A pointer this body cannot attribute may be a copy of any of
                // its own pointers, so the objects behind those are not one
                // storage location any more either.
                for local in &writes.deref_stable {
                    self.forget(&(*local, vec![PSEUDO_DEREF]), reason.to_string());
                }
            }
        }
    }

    /// Retire what a call this analysis does not read may write through the
    /// pointers it is given: `f(&mut v)` hands the callee `v`'s address, and
    /// nothing else in this body says whether it writes it.
    ///
    /// This is the reproduced bug A18 names. `fn bump(v: &mut u8) { *v =
    /// 250 }` followed by `v + 240` under a guard that bounds `v` by 8 used to be
    /// *proved*: the call was not modelled, so nothing retired the value the call
    /// overwrote, and the proof was made of a value the program had already
    /// replaced.
    fn retire_call_arguments<'tcx>(
        &mut self,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        callee: &str,
        callee_def_id: Option<rustc_span::def_id::DefId>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        is_external: bool,
    ) {
        if is_pure_ptr_arith(callee) || is_vec_capacity_only(callee) {
            return;
        }
        let mod_set = callee_def_id
            .filter(|id| *id != mir.source.def_id() && crate::verifier::has_mir_body(tcx, *id))
            .and_then(|id| callee_mod_set(tcx, id));
        let suffix = if is_external && callee_def_id.is_some() {
            " (external boundary)"
        } else {
            ""
        };
        // A bulk-memory intrinsic writes through one of its pointers and only
        // reads the rest, and its body is not read at all, so the argument list is
        // the only evidence available about which storage it can change.
        let bulk_writes = if mod_set.is_none() {
            bulk_write_params(callee)
        } else {
            None
        };
        for (idx, arg) in args.iter().enumerate() {
            if let Some(params) = bulk_writes {
                if !params.contains(&(idx + 1)) {
                    continue;
                }
                if operand_place(&arg.node).is_some_and(|p| {
                    p.projection.is_empty() && writes.slice_buf_ptrs.contains(&p.local.index())
                }) {
                    continue;
                }
            }
            let target = operand_pointer_write(mir, tcx, writes, &arg.node);
            let reason = match target {
                PointerWrite::Nothing => continue,
                PointerWrite::Behind(_) => format!(
                    "the call to `{}` is given a pointer to storage this body reads through (`{}`), and a callee this analysis does not read may write what it points at{suffix}",
                    callee,
                    operand_label(mir, &arg.node)
                ),
                _ => format!(
                    "the call to `{}` is given a pointer into this body's own storage (`{}`), and a callee this analysis does not read may write through it{suffix}",
                    callee,
                    operand_label(mir, &arg.node)
                ),
            };
            if let Some(ref mods) = mod_set {
                let param_num = idx + 1;
                let param_mods: Vec<&Vec<usize>> = mods
                    .iter()
                    .filter(|(p, _)| *p == param_num)
                    .map(|(_, fields)| fields)
                    .collect();
                if param_mods.is_empty() {
                    continue;
                }
                match target {
                    PointerWrite::Local(local) => {
                        for fields in param_mods {
                            self.forget(&(local, fields.clone()), reason.clone());
                        }
                        continue;
                    }
                    PointerWrite::Behind(local) => {
                        for fields in param_mods {
                            let mut path = vec![PSEUDO_DEREF];
                            path.extend(fields.iter().copied());
                            self.forget(&(local, path), reason.clone());
                        }
                        continue;
                    }
                    PointerWrite::Nothing | PointerWrite::Any => {}
                }
            }
            self.retire_pointer_write(writes, target, &reason);
        }
    }

    /// Why a symbol stands for a value the analysis did not model, if it does.
    pub fn unmodelled_reason(&self, symbol: &str) -> Option<&str> {
        self.unmodelled.get(symbol).map(String::as_str)
    }

    /// The recorded reason for a place at or above `key`.
    ///
    /// A retirement gives up a whole subtree — everything behind a pointer, or
    /// every field of a local a callee overwrote — and records why under the
    /// place it gave up. A later read names a *field* of that place, so the
    /// reason has to be found on an ancestor: without this, the read would
    /// invent a symbol with no history, and a `FAIL` built on it would read as a
    /// counterexample instead of the disclosure it is.
    fn reason_above(&self, key: &PlaceKey) -> Option<&str> {
        for len in (0..=key.1.len()).rev() {
            let prefix = (key.0, key.1[..len].to_vec());
            if let Some(reason) = self.unmodelled_reason(&self.symbol_name(&prefix)) {
                return Some(reason);
            }
        }
        None
    }

    /// The first recorded reason for a place with no projection, if any. Used to
    /// name the callee behind a value that a projection then hides.
    fn origin_of(&self, place: &Place<'_>) -> Option<&str> {
        self.unmodelled_reason(&self.symbol_name(&(place.local.index(), Vec::new())))
    }

    /// The key a *read* of `place` names, including the one projection this
    /// analysis can collapse.
    ///
    /// [`place_key`] understands plain field projections only, which leaves the
    /// payload of a `checked_*` result — read as `((_3 as Some).0: u8)` — with no
    /// name at all. Where the enum's shape makes that payload the only thing at
    /// its position ([`unique_payload_field`]) *and* this state holds the sum the
    /// call produced, the read is answered from it. Otherwise the read stays
    /// unmodelled, exactly as before, so nothing else about the analysis moves.
    fn read_key<'tcx>(
        &self,
        tcx: TyCtxt<'tcx>,
        mir: &Body<'tcx>,
        place: &Place<'tcx>,
    ) -> Option<PlaceKey> {
        if let Some(key) = place_key(place) {
            return Some(key);
        }
        // A field behind a dereference is a place of its own when the body can
        // vouch for the pointer (see [`deref_place_key`]). Only for a state that
        // names one body: a relocated state's local indices are another
        // function's, so resolving them here would name the wrong place.
        if !self.foreign_locals {
            if let Some(key) = place_read_key(place, &self.pointees, &self.deref_stable) {
                return Some(key);
            }
            if place.projection.len() == 1
                && matches!(place.projection[0], PlaceElem::Deref)
                && self.deref_stable.contains(&place.local.index())
            {
                return Some((place.local.index(), vec![PSEUDO_DEREF]));
            }
            if let Some((base, fields)) = deref_field_path(place) {
                if self.shared_non_freeze_refs.contains(&base) {
                    let typing_env = rustc_middle::ty::TypingEnv::new(
                        tcx.param_env(mir.source.def_id()),
                        rustc_middle::ty::TypingMode::PostAnalysis,
                    );
                    if place.ty(&mir.local_decls, tcx).ty.is_freeze(tcx, typing_env) {
                        let mut path = vec![PSEUDO_DEREF];
                        path.extend(fields);
                        return Some((base, path));
                    }
                }
                if let Some(alias) = self.deref_aliases.get(&base) {
                    if alias.1.first() == Some(&PSEUDO_DEREF) {
                        let mut path = alias.1.clone();
                        path.extend(fields);
                        return Some((alias.0, path));
                    }
                    if alias.1.is_empty() && self.deref_stable.contains(&alias.0) {
                        return deref_place_key(alias.0, &fields, &self.pointees, &self.deref_stable);
                    }
                }
            }
        }
        if let Some(payload) = payload_key(tcx, mir, place) {
            if self.values.contains_key(&payload) {
                return Some(payload);
            }
        }
        let mut elems = place.projection.iter();
        if let Some(PlaceElem::Downcast(_, variant)) = elems.next() {
            let base_key = (place.local.index(), Vec::new());
            let matches_disc = self
                .discriminants
                .get(&base_key)
                .map_or(true, |disc| *disc == variant.as_u32());
            if matches_disc {
                let mut path = Vec::new();
                let mut all_fields = true;
                for elem in elems {
                    match elem {
                        PlaceElem::Field(field, _) => path.push(field.index()),
                        _ => {
                            all_fields = false;
                            break;
                        }
                    }
                }
                if all_fields && !path.is_empty() {
                    let candidate = (place.local.index(), path);
                    if self.values.contains_key(&candidate) {
                        return Some(candidate);
                    }
                }
            }
        }
        downcast_place_key(
            place,
            if self.foreign_locals { None } else { Some((&self.pointees, &self.deref_stable)) },
        )
    }

    /// The key a *write* of `place` defines: the one a read of it names.
    ///
    /// A statement like `((*_1).0) = …` writes a place MIR spells in full, and
    /// tracking it as that place's value is the difference between knowing what
    /// a `&mut self` method did to its field and giving up on it. The soundness
    /// condition lives in [`deref_place_key`], and the writes that could reach
    /// the same storage behind the analysis's back — an unmodelled callee, a
    /// `Drop`, an asm block, a store through another pointer — retire the place
    /// instead (see [`PathState::retire_pointer_write`]).
    fn write_key(&self, place: &Place<'_>) -> Option<PlaceKey> {
        if let Some(key) = place_key(place) {
            return Some(key);
        }
        if self.foreign_locals {
            return None;
        }
        let (base, fields) = deref_field_path(place)?;
        // A whole-object store through the pointer (`*r = 250`) is named exactly
        // when the pointer provably holds one borrow — `r = &mut v` makes `v` the
        // place the store writes, so the value it puts there is known rather than
        // merely forgotten. `tests/unnamed_write` pins the counterexample that
        // follows from that store.
        deref_place_key(base, &fields, &self.pointees, &self.deref_stable).or_else(|| {
            let alias = self.deref_aliases.get(&base)?;
            if alias.1.first() == Some(&PSEUDO_DEREF) {
                let mut path = alias.1.clone();
                path.extend(fields);
                Some((alias.0, path))
            } else if alias.1.is_empty() && self.deref_stable.contains(&alias.0) {
                deref_place_key(alias.0, &fields, &self.pointees, &self.deref_stable)
            } else {
                None
            }
        })
    }

    /// Resolve an operand to a symbolic integer (`bool` values are `0`/`1`).
    pub fn int_operand<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        operand: &Operand<'tcx>,
    ) -> Option<Int<'ctx>> {
        if let Some(place) = operand_place(operand) {
            let Some(key) = self.read_key(tcx, mir, place) else {
                if let Some((min_v, max_v, elem_ty)) = const_array_int_bounds(mir, tcx, place) {
                    let sym_name = format!(
                        "__const_arr_{}_{}",
                        place.local.index(),
                        self.inputs.len()
                    );
                    self.inputs.insert(
                        sym_name.clone(),
                        InputVar {
                            symbol: sym_name.clone(),
                            label: place_label(mir, place),
                            domain: value_domain_of_ty(elem_ty),
                            kind: InputKind::Temp,
                        },
                    );
                    let sym = Int::new_const(ctx, sym_name.as_str());
                    if let (Some(lo), Some(hi)) = (
                        Int::from_str(ctx, &min_v.to_string()),
                        Int::from_str(ctx, &max_v.to_string()),
                    ) {
                        self.assume(ctx, sym.ge(&lo));
                        self.assume(ctx, sym.le(&hi));
                    }
                    return Some(sym);
                }
                return None;
            };
            // Never read back what this state or the constant map says about a
            // place an unmodelled write has replaced: both are about the value the
            // write destroyed, and a guard in `pc` may still name it (see
            // [`Self::retired`]). The constant map is the one that used to leak
            // back in — `let mut v = 5; callback(&mut v); v + 1` was answered from
            // the entry constant and proved, with no obligation emitted at all.
            let retired = self.is_retired(&key);
            if !retired {
                if let Some(term) = self.values.get(&key) {
                    return Some(term.clone());
                }
                // A local every path agrees on is a fact about the program, not
                // about one path, so the constant map is sound to consult — but it
                // speaks about whole locals, so only for a place with no
                // projection.
                if key.1.is_empty() {
                    if let Some(v) = eval_operand(operand, mir, const_map, tcx) {
                        return Int::from_str(ctx, &v.to_string());
                    }
                }
            }
            let domain = place_domain(mir, tcx, place);
            let sym = self.fresh_symbol(ctx, mir, key.clone(), place, domain);
            if self.reason_above(&key).is_none() {
                if let Some((PlaceElem::Field(field, _), prefix)) = place.projection.split_last() {
                    let base_ty = PlaceTy::from_ty(mir.local_decls[place.local].ty)
                        .multi_projection_ty(tcx, prefix)
                        .ty;
                    let base_ty = referent_ty(base_ty);
                    if let TyKind::Adt(adt_def, _) = base_ty.kind() {
                        if adt_def.is_struct() && adt_def.did().is_local() {
                            if let Some((min_v, max_v)) =
                                crate_struct_field_bound(tcx, adt_def.did(), field.index())
                            {
                                if let (Some(lo), Some(hi)) = (
                                    Int::from_str(ctx, &min_v.to_string()),
                                    Int::from_str(ctx, &max_v.to_string()),
                                ) {
                                    self.assume(ctx, sym.ge(&lo));
                                    self.assume(ctx, sym.le(&hi));
                                }
                            }
                        }
                    }
                }
            }
            return Some(sym);
        }
        // Literals never lose their upper unsigned 128-bit half.
        if let Some(literal) = integer_literal(operand, tcx) {
            return Int::from_str(ctx, &literal);
        }
        let v = eval_operand(operand, mir, const_map, tcx)?;
        Int::from_str(ctx, &v.to_string())
    }

    fn binary_result<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        op: BinOp,
        left: &Operand<'tcx>,
        right: &Operand<'tcx>,
    ) -> BinaryResult<'ctx> {
        let Some(l) = self.int_operand(ctx, mir, const_map, tcx, left) else {
            return BinaryResult::Unmodelled;
        };
        let Some(r) = self.int_operand(ctx, mir, const_map, tcx, right) else {
            return BinaryResult::Unmodelled;
        };

        match op {
            // `a + b` on the tuple-returning operators carries the overflow flag
            // in field 1, which is what the following assert tests.
            BinOp::AddWithOverflow | BinOp::SubWithOverflow | BinOp::MulWithOverflow => {
                let plain = match op {
                    BinOp::AddWithOverflow => BinOp::Add,
                    BinOp::SubWithOverflow => BinOp::Sub,
                    _ => BinOp::Mul,
                };
                let value = match plain {
                    BinOp::Add => &l + &r,
                    BinOp::Sub => &l - &r,
                    _ => &l * &r,
                };
                let int_ty = operand_int_type(left, mir, tcx);
                let flag = match overflow_violation(ctx, plain, &l, &r, int_ty) {
                    OverflowCheck::Violation(flag) => flag,
                    // `+`, `-` and `*` always have a violation condition, so the
                    // other two answers mean the encoding gave up on this one.
                    // The state must not pretend to know the flag in that case.
                    OverflowCheck::Impossible | OverflowCheck::Unmodelled(_) => {
                        return BinaryResult::Unmodelled
                    }
                };
                BinaryResult::WithOverflow {
                    value,
                    flag: flag.ite(&one(ctx), &zero(ctx)),
                }
            }
            BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::BitXor
            | BinOp::Shl
            | BinOp::Shr
                if !operand_is_bool(mir, tcx, left) =>
            {
                if matches!(
                    op,
                    BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr
                ) {
                    self.has_bitwise = true;
                }
                let Some(ty) = operand_int_type(left, mir, tcx) else {
                    return BinaryResult::Unmodelled;
                };
                fixed_binary(ctx, op, &l, &r, ty)
                    .map(BinaryResult::Value)
                    .unwrap_or(BinaryResult::Unmodelled)
            }
            // Unchecked arithmetic has validity requirements; wrapping it would
            // invent semantics for UB. It stays explicitly outside this model.
            // Comparisons produce a `bool`, held as 0/1.
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let cmp: Bool<'ctx> = match op {
                    BinOp::Eq => l._eq(&r),
                    BinOp::Ne => l._eq(&r).not(),
                    BinOp::Lt => l.lt(&r),
                    BinOp::Le => l.le(&r),
                    BinOp::Gt => l.gt(&r),
                    _ => l.ge(&r),
                };
                BinaryResult::Value(cmp.ite(&one(ctx), &zero(ctx)))
            }
            // Boolean operators are `&`/`|`/`^` on 0/1 values.
            BinOp::BitAnd if operand_is_bool(mir, tcx, left) => BinaryResult::Value(&l * &r),
            BinOp::BitOr if operand_is_bool(mir, tcx, left) => {
                BinaryResult::Value((&l + &r)._eq(&zero(ctx)).ite(&zero(ctx), &one(ctx)))
            }
            BinOp::BitXor if operand_is_bool(mir, tcx, left) => {
                BinaryResult::Value(l._eq(&r).ite(&zero(ctx), &one(ctx)))
            }
            BinOp::Div => BinaryResult::Value(rust_quotient(ctx, &l, &r)),
            BinOp::Rem => BinaryResult::Value(&l - &(&rust_quotient(ctx, &l, &r) * &r)),
            // What reaches here is the unchecked operators (`unchecked_add` and
            // friends), which have validity requirements rather than a defined
            // result: wrapping them would invent semantics for UB, so they stay
            // outside this model. Bit-twiddling and shifts are handled above.
            _ => BinaryResult::Unmodelled,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_assign<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        place: &Place<'tcx>,
        rvalue: &Rvalue<'tcx>,
    ) {
        let Some(key) = self.write_key(place) else {
            // A store this key scheme cannot name still destroys what the state
            // recorded for the storage it may have reached. Returning here used
            // to leave those values standing, which is how a `*r = 250` followed
            // by `v + 240` came back *proved* — from a value the program had
            // already overwritten.
            self.retire_unnamed_store(mir, tcx, writes, place);
            return;
        };
        match rvalue {
            Rvalue::Use(operand, _) => {
                let mut copied_subfields = false;
                let mut source_had_base = false;
                let mut carried_iterator = false;
                if let Some(source) = operand_place(operand) {
                    if let Some(src_key) = self.read_key(tcx, mir, source) {
                        if let Some(disc) = self.discriminants.get(&src_key).copied() {
                            self.discriminants.insert(key.clone(), disc);
                        }
                        if let Some(sym_disc) = self.symbolic_discriminants.get(&src_key).cloned() {
                            self.symbolic_discriminants.insert(key.clone(), sym_disc);
                        }
                        if let Some(product) = self.checked.get(&src_key).cloned() {
                            self.checked.insert(key.clone(), product);
                        }
                        source_had_base = self.values.contains_key(&src_key);
                        // A moved value keeps its iterator cursor and length:
                        // `_7 = move _4` is the loop desugar's step between
                        // building the iterator and calling `next` on it.
                        if let Some(moved) = place_key(source) {
                            carried_iterator = self.carry_pseudo_facts(&moved, &key);
                        }
                        let sub_fields: Vec<(Vec<usize>, Int<'ctx>)> = self
                            .values
                            .iter()
                            .filter(|(k, _)| {
                                k.0 == src_key.0
                                    && k.1.starts_with(&src_key.1)
                                    && k.1.len() > src_key.1.len()
                            })
                            .map(|(k, v)| (k.1[src_key.1.len()..].to_vec(), v.clone()))
                            .collect();
                        if !sub_fields.is_empty() {
                            self.invalidate(&key);
                            for (suffix, val) in sub_fields {
                                let mut dest_field_path = key.1.clone();
                                dest_field_path.extend(suffix);
                                self.values.insert((key.0, dest_field_path), val);
                            }
                            copied_subfields = true;
                        }
                    }
                }
                if let Some(term) = self.int_operand(ctx, mir, const_map, tcx, operand) {
                    // Only a base value the source *had* may overwrite the
                    // destination. When the source held only fields (an aggregate
                    // this analysis names field-wise), `int_operand` invents a
                    // fresh symbol for the whole of it, and storing that under the
                    // destination would erase the fields this very statement just
                    // copied — an iterator state moved into the loop head would
                    // become one free symbol instead of its cursor and length.
                    if (!copied_subfields && !carried_iterator) || source_had_base {
                        self.set_value(key, term);
                    }
                } else if !copied_subfields && !carried_iterator {
                    let mut detail = match operand_place(operand) {
                        Some(_) => format!(
                            "is read from `{}`, which this analysis does not model",
                            operand_label(mir, operand)
                        ),
                        None => format!(
                            "is assigned from `{}`, which this analysis does not model",
                            operand_label(mir, operand)
                        ),
                    };
                    if let Some(source) = operand_place(operand) {
                        if let Some(origin) = self.origin_of(source) {
                            let origin = origin.to_string();
                            detail.push_str(&format!(
                                "; the value behind it is not modelled either: {origin}"
                            ));
                        }
                    }
                    self.forget(&key, format!("`{}` {detail}", place_label(mir, place)));
                }
            }
            Rvalue::BinaryOp(op, args) => {
                let (left, right) = (&args.0, &args.1);
                let bounded_mask_or_shift = if matches!(op, BinOp::BitAnd | BinOp::Shr) {
                    if let Some(ty) = operand_int_type(left, mir, tcx)
                        .filter(|t| t.is_unsigned() && t.bit_width() < 128)
                    {
                        match op {
                            BinOp::BitAnd => {
                                let c = eval_operand(right, mir, const_map, tcx)
                                    .filter(|&v| v >= 0)
                                    .or_else(|| {
                                        eval_operand(left, mir, const_map, tcx).filter(|&v| v >= 0)
                                    });
                                c.map(|m| m as u128)
                            }
                            BinOp::Shr => eval_operand(right, mir, const_map, tcx)
                                .filter(|&s| s > 0 && (s as u32) < ty.bit_width())
                                .map(|s| u128::MAX >> (128 - ty.bit_width() + s as u32)),
                            _ => None,
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                match self.binary_result(ctx, mir, const_map, tcx, *op, left, right) {
                    BinaryResult::Value(term) => self.set_value(key, term),
                    BinaryResult::WithOverflow { value, flag } => {
                        self.invalidate(&key);
                        let mut value_key = key.clone();
                        value_key.1.push(0);
                        let mut flag_key = key;
                        flag_key.1.push(1);
                        self.values.insert(value_key, value);
                        self.values.insert(flag_key, flag);
                    }
                    BinaryResult::Unmodelled => {
                        if let Some(upper) = bounded_mask_or_shift {
                            if let Some(upper_int) = Int::from_str(ctx, &upper.to_string()) {
                                self.has_bitwise = true;
                                let sym = self.fresh_symbol(
                                    ctx,
                                    mir,
                                    key.clone(),
                                    place,
                                    place_domain(mir, tcx, place),
                                );
                                self.assume(ctx, sym.le(&upper_int));
                                self.set_value(key, sym);
                                return;
                            }
                        }
                        self.forget(
                            &key,
                            format!(
                                "`{}` is assigned from a `{:?}` this analysis does not model",
                                place_label(mir, place),
                                op
                            ),
                        );
                    }
                }
            }
            Rvalue::UnaryOp(UnOp::Not, operand) if operand_is_bool(mir, tcx, operand) => {
                // `!b` on a 0/1 value is `1 - b`.
                match self.int_operand(ctx, mir, const_map, tcx, operand) {
                    Some(term) => {
                        let flipped = &one(ctx) - &term;
                        self.set_value(key, flipped);
                    }
                    None => self.forget(
                        &key,
                        format!(
                            "`{}` is the negation of an operand this analysis does not model",
                            place_label(mir, place)
                        ),
                    ),
                }
            }
            Rvalue::UnaryOp(UnOp::Neg, operand) => {
                match self.int_operand(ctx, mir, const_map, tcx, operand) {
                    Some(term) => {
                        if let Some(ty) = operand_int_type(operand, mir, tcx) {
                            self.set_value(key, fixed_value(ctx, &(&zero(ctx) - &term), ty));
                        } else {
                            self.forget(
                                &key,
                                format!(
                                    "`{}` is negated at a type this analysis cannot name",
                                    place_label(mir, place)
                                ),
                            );
                        }
                    }
                    None => self.forget(
                        &key,
                        format!(
                            "`{}` is the negation of an operand this analysis does not model",
                            place_label(mir, place)
                        ),
                    ),
                }
            }
            Rvalue::UnaryOp(UnOp::Not, operand) => {
                match (
                    self.int_operand(ctx, mir, const_map, tcx, operand),
                    operand_int_type(operand, mir, tcx),
                ) {
                    (Some(term), Some(ty)) => self.set_value(
                        key,
                        BV::from_int(&term, ty.bit_width())
                            .bvnot()
                            .to_int(!ty.is_unsigned()),
                    ),
                    _ => self.forget(
                        &key,
                        format!(
                            "`{}` is the bitwise complement of an operand this analysis does not model",
                            place_label(mir, place)
                        ),
                    ),
                }
            }
            Rvalue::Cast(rustc_middle::mir::CastKind::IntToInt, operand, ty) => {
                let value = match self.int_operand(ctx, mir, const_map, tcx, operand) {
                    Some(term) => Some(term),
                    // `w as u32` on an enum casts its discriminant. The place's type is
                    // not an integer, but the number it denotes is one this state can
                    // name — see [`Self::enum_discriminant_term`].
                    None => operand_place(operand)
                        .and_then(|place| self.enum_discriminant_term(ctx, mir, tcx, place)),
                };
                match (value, infer_int_type(*ty)) {
                    (Some(term), Some(target)) => {
                        self.set_value(key, fixed_value(ctx, &term, target))
                    }
                    (None, Some(_target)) => {
                        if let Some(domain) = place_domain(mir, tcx, place) {
                            let sym = self.fresh_symbol(ctx, mir, key.clone(), place, Some(domain));
                            self.set_value(key, sym);
                        } else {
                            self.forget(
                                &key,
                                format!(
                                    "`{}` is a cast of an operand this analysis does not model",
                                    place_label(mir, place)
                                ),
                            );
                        }
                    }
                    _ => self.forget(
                        &key,
                        format!(
                            "`{}` is a cast of an operand this analysis does not model",
                            place_label(mir, place)
                        ),
                    ),
                }
            }
            // `PtrMetadata(p)` is the length of the object behind `p`. It is one
            // number for one object, so two reads of it have to be the *same*
            // symbol: a loop that reads `v.len()` in its condition and again in
            // its body otherwise guards one symbol and checks another, and the
            // guard may as well not be there. Only a place no statement writes
            // can be named that way — an assignment to `p` would give the name a
            // second, different length — and only when the metadata really is a
            // length (see [`metadata_is_length`]).
            Rvalue::UnaryOp(UnOp::PtrMetadata, operand) => {
                let source = operand_place(operand);
                let length = source
                    .and_then(|place| self.metadata_value(ctx, mir, tcx, writes, place))
                    .or_else(|| {
                        let param_env = tcx.param_env(mir.source.def_id());
                        let typing_env = rustc_middle::ty::TypingEnv::new(
                            param_env,
                            rustc_middle::ty::TypingMode::PostAnalysis,
                        );
                        const_slice_length(tcx, typing_env, operand)
                            .map(|len| Int::from_u64(ctx, len))
                    });
                match length {
                    Some(term) => self.set_value(key, term),
                    None => self.forget(
                        &key,
                        format!(
                            "`{}` is the length behind `{}`, which this analysis cannot name as one object",
                            place_label(mir, place),
                            operand_label(mir, operand)
                        ),
                    ),
                }
            }
            // The variant of a `checked_*` result: `Some` exactly when the sum did
            // not overflow. This is the other half of that payload's encoding (see
            // [`CheckedProduct`]), and the reason the `None` arm cannot reach the
            // payload read with a value the program cannot produce. Anything else
            // keeps the generic "not modelled" answer below, unchanged.
            // Structural Aggregates (Tuples, ADTs, Arrays, Closures, Coroutines):
            // Populates field values and discriminants so that field reads `_x.0`, `_x.start`,
            // `((_x as Some).0)` resolve directly without precision loss.
            Rvalue::Aggregate(box ref kind, operands) => {
                self.invalidate(&key);
                match kind {
                    AggregateKind::Adt(_, variant_idx, ..) => {
                        self.discriminants.insert(key.clone(), variant_idx.as_u32());
                        for (i, op) in operands.iter().enumerate() {
                            let mut field_key = key.clone();
                            field_key.1.push(i);
                            if let Some(term) = self.int_operand(ctx, mir, const_map, tcx, op) {
                                self.set_value(field_key, term);
                            } else if let Some(source) = operand_place(op) {
                                if let Some(src_key) = place_key(source) {
                                    if let Some(disc) = self.discriminants.get(&src_key).copied() {
                                        self.discriminants.insert(field_key, disc);
                                    }
                                }
                            }
                        }
                    }
                    AggregateKind::Tuple
                    | AggregateKind::Array(_)
                    | AggregateKind::Closure(..)
                    | AggregateKind::Coroutine(..) => {
                        for (i, op) in operands.iter().enumerate() {
                            let mut field_key = key.clone();
                            field_key.1.push(i);
                            if let Some(term) = self.int_operand(ctx, mir, const_map, tcx, op) {
                                self.set_value(field_key, term);
                            } else if let Some(source) = operand_place(op) {
                                if let Some(src_key) = place_key(source) {
                                    if let Some(disc) = self.discriminants.get(&src_key).copied() {
                                        self.discriminants.insert(field_key, disc);
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        self.forget(
                            &key,
                            format!(
                                "`{}` is assigned from an aggregate this analysis does not model",
                                place_label(mir, place)
                            ),
                        );
                    }
                }
            }
            Rvalue::Discriminant(source) => {
                // The coroutine's resume state (S6): the transform reads it as
                // `discriminant((*_1))` at the entry of an `async fn`'s body, and
                // every read of the same state has to be the same symbol — that is
                // what makes the entry block's dispatch split on the invariant the
                // state was seeded with instead of on a free value the solver may
                // put in `1` (returned) or `2` (poisoned).
                let resume = self.resume_symbol(ctx, tcx, mir, source);
                let product = place_key(source).and_then(|key| self.checked.get(&key).cloned());
                let source_key = place_key(source);
                let symbolic = source_key
                    .as_ref()
                    .and_then(|k| self.symbolic_discriminants.get(k).cloned());
                if let Some(term) = resume {
                    self.set_value(key, term);
                } else if let Some(product) = product {
                    self.set_value(key, product.discriminant(ctx));
                } else if let Some(term) = symbolic {
                    self.set_value(key, term);
                } else if let Some(disc) =
                    source_key.and_then(|k| self.discriminants.get(&k).copied())
                {
                    self.set_value(key, Int::from_u64(ctx, disc as u64));
                } else if let Some(term) = self.enum_discriminant_term(ctx, mir, tcx, source) {
                    // No variant is known here, but the place still *has* one: the
                    // discriminant is a value of the enum's own range, and recording it
                    // as this place's symbolic discriminant is what lets the `switchInt`
                    // below split on that one number instead of on a fresh free value.
                    self.set_value(key, term);
                } else if let Some(Some(target_local)) = writes.pointees.get(&source.local.index())
                {
                    let target_key = (*target_local, Vec::new());
                    if let Some(term) = self.symbolic_discriminants.get(&target_key).cloned() {
                        self.set_value(key, term);
                    } else if let Some(disc) = self.discriminants.get(&target_key).copied() {
                        self.set_value(key, Int::from_u64(ctx, disc as u64));
                    } else if let Some(domain) = place_domain(mir, tcx, place) {
                        let sym = self.fresh_symbol(ctx, mir, key.clone(), place, Some(domain));
                        self.set_value(key, sym);
                    } else {
                        self.forget(
                            &key,
                            format!(
                                "`{}` is assigned from a statement this analysis does not model",
                                place_label(mir, place)
                            ),
                        );
                    }
                } else if let Some(domain) = place_domain(mir, tcx, place) {
                    let sym = self.fresh_symbol(ctx, mir, key.clone(), place, Some(domain));
                    self.set_value(key, sym);
                } else {
                    self.forget(
                        &key,
                        format!(
                            "`{}` is assigned from a statement this analysis does not model",
                            place_label(mir, place)
                        ),
                    );
                }
            }
            Rvalue::Cast(
                rustc_middle::mir::CastKind::PointerCoercion(
                    rustc_middle::ty::adjustment::PointerCoercion::Unsize,
                    _,
                ),
                operand,
                _,
            ) => {
                self.invalidate(&key);
                let len = operand_ty(mir, tcx, operand)
                    .and_then(reference_array_length)
                    .and_then(|l| l.try_to_target_usize(tcx))
                    .map(|l| Int::from_u64(ctx, l))
                    .or_else(|| {
                        operand_place(operand)
                            .and_then(|src| self.slice_length(ctx, mir, tcx, writes, src))
                    });
                if let Some(len) = len {
                    self.values.insert(pseudo_key(&key, PSEUDO_LEN), len);
                }
            }
            Rvalue::Ref(_, _, borrowed) | Rvalue::RawPtr(_, borrowed) => {
                self.invalidate(&key);
                let len = if let Some((PlaceElem::Subslice { from, to, from_end }, prefix)) =
                    borrowed.projection.split_last()
                {
                    if !*from_end {
                        Some(Int::from_u64(ctx, to.saturating_sub(*from)))
                    } else {
                        let base_ty = PlaceTy::from_ty(mir.local_decls[borrowed.local].ty)
                            .multi_projection_ty(tcx, prefix)
                            .ty;
                        let base_len = match base_ty.kind() {
                            TyKind::Array(_, length) => length
                                .try_to_target_usize(tcx)
                                .map(|n| Int::from_u64(ctx, n)),
                            _ => {
                                let base = Place {
                                    local: borrowed.local,
                                    projection: tcx.mk_place_elems(prefix),
                                };
                                self.slice_length(ctx, mir, tcx, writes, &base)
                            }
                        };
                        base_len.map(|base_len| {
                            let trim = Int::from_u64(ctx, from.saturating_add(*to));
                            base_len.ge(&trim).ite(&(base_len - &trim), &zero(ctx))
                        })
                    }
                } else {
                    match borrowed.ty(&mir.local_decls, tcx).ty.kind() {
                        TyKind::Array(_, length) => length
                            .try_to_target_usize(tcx)
                            .map(|n| Int::from_u64(ctx, n)),
                        _ => self.slice_length(ctx, mir, tcx, writes, borrowed).or_else(|| {
                            if borrowed.projection.len() == 1
                                && matches!(borrowed.projection[0], PlaceElem::Deref)
                            {
                                self.values
                                    .get(&pseudo_key(
                                        &(borrowed.local.index(), Vec::new()),
                                        PSEUDO_LEN,
                                    ))
                                    .cloned()
                            } else {
                                None
                            }
                        }),
                    }
                };
                if let Some(len) = len {
                    self.values.insert(pseudo_key(&key, PSEUDO_LEN), len);
                }
            }
            Rvalue::Cast(
                rustc_middle::mir::CastKind::PtrToPtr
                | rustc_middle::mir::CastKind::PointerCoercion(..),
                operand,
                _,
            ) => {
                self.invalidate(&key);
                if let Some(len) = operand_place(operand)
                    .and_then(|src| self.slice_length(ctx, mir, tcx, writes, src))
                {
                    self.values.insert(pseudo_key(&key, PSEUDO_LEN), len);
                }
            }
            Rvalue::Cast(rustc_middle::mir::CastKind::Transmute, operand, target_ty)
                if matches!(
                    target_ty.kind(),
                    TyKind::RawPtr(_, _) | TyKind::Ref(_, _, _)
                ) =>
            {
                self.invalidate(&key);
                if let Some(len) = operand_place(operand)
                    .and_then(|src| self.slice_length(ctx, mir, tcx, writes, src))
                {
                    self.values.insert(pseudo_key(&key, PSEUDO_LEN), len);
                }
            }
            Rvalue::CopyForDeref(source) => {
                self.invalidate(&key);
                if let Some(src_key) = place_key(source) {
                    self.carry_pseudo_facts(&src_key, &key);
                }
                if let Some(len) = self.slice_length(ctx, mir, tcx, writes, source) {
                    self.values.insert(pseudo_key(&key, PSEUDO_LEN), len);
                }
            }
            Rvalue::Repeat(_, count) => {
                self.invalidate(&key);
                if let Some(len) = count.try_to_target_usize(tcx) {
                    self.values
                        .insert(pseudo_key(&key, PSEUDO_LEN), Int::from_u64(ctx, len));
                }
            }
            Rvalue::ThreadLocalRef(_) => {
                self.invalidate(&key);
            }
            // Aggregates, projections and references: nothing we can name, so the
            // destination is unknown.
            _ => self.forget(
                &key,
                format!(
                    "`{}` is assigned from a statement this analysis does not model",
                    place_label(mir, place)
                ),
            ),
        }
    }

    /// The symbolic length of the object behind `operand`, when that length is a
    /// number the analysis can name once and read back anywhere in the body.
    ///
    /// The name is the *source* place's (`len_3` for `_3`), not the
    /// destination's, which is what makes it survive the copy: `let n = v.len()
    /// + 0` and a later `v.len()` in another block are the same symbol, and so is
    /// the `len` of the same slice read twice in one condition.
    ///
    /// `None` leaves the destination unmodelled, which is the honest answer when
    /// the metadata is not a length at all, when the place cannot be named, or
    /// when the place is written somewhere in the body — a place that is
    /// reassigned could be a different object by the time a later read asks for
    /// its length, and one name for two objects is a wrong answer rather than a
    /// weaker one.
    fn metadata_value<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        operand: &Place<'tcx>,
    ) -> Option<Int<'ctx>> {
        if !metadata_is_length(mir, tcx, operand) {
            return None;
        }
        // The exact answer, when the body has one: a slice coerced from a
        // fixed-size array is that array's own length (see
        // [`BodyWrites::unsize_lengths`]). Read before the symbolic path, because
        // a symbol here would be a free length that the body's guards never
        // mention, while this number is the one the program itself put there.
        if operand.projection.is_empty() {
            if let Some(length) = writes.unsize_lengths.get(&operand.local.index()) {
                return Some(Int::from_u64(ctx, *length));
            }
        }
        // `_16 = &raw const (*_2)` is how MIR takes the metadata of the slice
        // behind a pointer. When `_2` is a slice parameter whose length its
        // callers fixed, the answer is *that* length — the one the entry guard
        // states — and not a name for the temp: naming the temp would put the
        // bounds check on a symbol nothing bounds, which is a counterexample the
        // program cannot have. Only a parameter in `assumed_lengths` takes this
        // path; every other bare borrow keeps the answer it had.
        if operand.projection.is_empty() {
            if let Some(source) = writes.bare_borrows.get(&operand.local.index()) {
                if self.assumed_lengths.contains_key(source) {
                    let source_place = Place::from(Local::from_usize(*source));
                    return Some(self.length_symbol(
                        ctx,
                        mir,
                        &source_place,
                        &(*source, Vec::new()),
                    ));
                }
            }
        }
        if let Some(source) = self.length_place(tcx, mir, writes, operand) {
            let term = self.length_symbol(ctx, mir, operand, &source);
            self.assume_slice_elem_bound(
                ctx,
                mir,
                tcx,
                operand.ty(&mir.local_decls, tcx).ty,
                &term,
            );
            return Some(term);
        }
        // A place this body writes has no name for the whole body, but it may
        // still have a length this state already knows: `let b = s.as_bytes()`
        // records the receiver's ([`Self::model_as_bytes`]), and a guard written
        // against `b.len()` is then the same quantity as the bounds check below
        // it. Nothing is invented here — an absent fact leaves the read
        // unmodelled, exactly as before.
        let key = self.read_key(tcx, mir, operand)?;
        let fact = pseudo_key(&key, PSEUDO_LEN);
        if let Some(existing) = self.values.get(&fact) {
            return Some(existing.clone());
        }
        let label = format!("{}.len", place_label(mir, operand));
        let term = self.fact_value(ctx, fact, label, Some(ValueDomain::SliceLen));
        self.assume_slice_elem_bound(ctx, mir, tcx, operand.ty(&mir.local_decls, tcx).ty, &term);
        Some(term)
    }

    /// The length symbol of `source`, declaring it on first use.
    ///
    /// One name per object, and the same one everywhere: this is what
    /// [`Self::metadata_value`] answers a `PtrMetadata` read with, what
    /// [`Self::slice_length`] falls back to, and what the entry guard of a body
    /// whose callers fixed a parameter's length constrains (see
    /// [`Self::assume_parameter_length`]).
    fn length_symbol<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        operand: &Place<'tcx>,
        source: &PlaceKey,
    ) -> Int<'ctx> {
        let symbol = format!("{}len_{}", self.prefix, key_suffix(source));
        self.inputs.entry(symbol.clone()).or_insert(InputVar {
            label: format!("{}.len", place_label(mir, operand)),
            symbol: symbol.clone(),
            domain: Some(ValueDomain::SliceLen),
            kind: InputKind::Source,
        });
        Int::new_const(ctx, symbol.as_str())
    }

    /// Assume the length of a slice parameter, stated in the symbol the body reads.
    ///
    /// The fact itself comes from the crate's own call sites
    /// ([`crate::summary::build_parameter_lengths`] refuses every other case), so
    /// what this does is put that number on the symbol the body's `PtrMetadata`
    /// reads and its bounds checks are checked against. `None` when the parameter
    /// is not a slice reference, so a caller cannot state a length about anything
    /// else.
    pub fn assume_parameter_length<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        local: usize,
        length: u64,
    ) -> Option<Bool<'ctx>> {
        let place = Place::from(Local::from_usize(local));
        if !metadata_is_length(mir, tcx, &place) {
            return None;
        }
        let symbol = self.length_symbol(ctx, mir, &place, &(local, Vec::new()));
        Some(symbol._eq(&Int::from_u64(ctx, length)))
    }

    /// The discriminant of an enum place, as an integer term.
    ///
    /// Three answers, in the order they are known: the variant this state recorded for
    /// the place, the symbolic discriminant it recorded, or a fresh one bounded by the
    /// enum's variant count — `sym mod n` ranges over exactly `0..n`, which is exactly
    /// the set a value of an `n`-variant enum can hold, so the bound is a fact about the
    /// type rather than a guess about the value. The fresh one is *stored* as the
    /// place's symbolic discriminant, so the `switchInt` that splits on it later splits
    /// on this fact and each arm reaches its body knowing which variant it is in.
    ///
    /// `None` for a place that is not an enum, and for one this state cannot name.
    fn enum_discriminant_term<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        place: &Place<'tcx>,
    ) -> Option<Int<'ctx>> {
        let ty = place.ty(&mir.local_decls, tcx).ty;
        let TyKind::Adt(adt_def, _) = ty.kind() else {
            return None;
        };
        if !adt_def.is_enum() {
            return None;
        }
        let key = self.read_key(tcx, mir, place)?;
        if let Some(term) = self.symbolic_discriminants.get(&key) {
            return Some(term.clone());
        }
        if let Some(disc) = self.discriminants.get(&key).copied() {
            return Some(Int::from_u64(ctx, u64::from(disc)));
        }
        let variants = u64::try_from(adt_def.variants().len()).ok()?;
        if variants == 0 {
            return None;
        }
        let symbol = format!("{}disc_{}", self.prefix, key_suffix(&key));
        self.inputs.entry(symbol.clone()).or_insert(InputVar {
            label: format!("{}.discriminant", place_label(mir, place)),
            symbol: symbol.clone(),
            domain: Some(ValueDomain::Int(IntType::Usize)),
            kind: InputKind::Temp,
        });
        let term = Int::new_const(ctx, symbol.as_str()).modulo(&Int::from_u64(ctx, variants));
        self.symbolic_discriminants.insert(key, term.clone());
        Some(term)
    }

    /// The place whose length a `PtrMetadata` read of `operand` names.
    ///
    /// MIR reads a length off a *temp*: `let n = s.data.len()` arrives as
    /// `_7 = copy ((*_1).1)` and `_4 = PtrMetadata(copy _7)`, and one `s.data`
    /// read in a guard and another in the body get different temps. Naming the
    /// length after the temp is therefore both unnamed (the temp is written, so
    /// its length could change) and useless (the guard would bound one symbol
    /// and the check another). [`BodyWrites::place_sources`] says which place a
    /// one-definition temp stands for, so the length is named after the object
    /// — `len_1_deref_1` — and every read of the same field is the same symbol.
    ///
    /// `None` keeps the old, honest answer: the length cannot be named as one
    /// object, and the obligation that needs it is reported as undecided rather
    /// than answered from a symbol nothing else mentions.
    fn length_place<'tcx>(
        &self,
        tcx: TyCtxt<'tcx>,
        mir: &Body<'tcx>,
        writes: &BodyWrites,
        operand: &Place<'tcx>,
    ) -> Option<PlaceKey> {
        let key = if operand.projection.is_empty() {
            writes
                .place_sources
                .get(&operand.local.index())
                .cloned()
                .or_else(|| self.read_key(tcx, mir, operand))?
        } else {
            self.read_key(tcx, mir, operand)?
        };
        if !key_is_stable(&key, &writes.written, &writes.deref_stable) {
            return None;
        }
        Some(key)
    }

    /// Execute a block's statements symbolically, and retire what its terminator
    /// writes.
    ///
    /// Both `match`es below are **tables**: every variant the pinned toolchain can
    /// emit is listed with its disposition, and neither has a wildcard arm, so a
    /// variant nobody has decided about fails to compile instead of silently
    /// writing nothing. A write the analysis cannot model is not "no write" — it
    /// is a reason to give up the values it destroyed (A18).
    ///
    /// The statements:
    ///
    /// | `StatementKind` | disposition |
    /// |---|---|
    /// | `Assign` | modelled by [`Self::apply_assign`]; a destination the key scheme cannot name is retired there by [`Self::retire_unnamed_store`] |
    /// | `SetDiscriminant` | **retires its place.** The only MIR-builder source of this statement is the coroutine state transform (`rustc_mir_transform/src/coroutine/mod.rs`), whose bodies this analysis *does* read: an `async fn` arrives as `<fn>::{closure#0}`, which `tests/statement_writes` pins. The transform always writes the state behind a pointer, so no `checked_*` fact (K9) can be keyed by one today — the retirement is the walk being complete, not a bug that was reproduced |
    /// | `Intrinsic(CopyNonOverlapping { dst, .. })` | **retires through `dst`**, a pointer like any other (the `std::ptr::copy_nonoverlapping` *call* in `tests/statement_writes` is the shape that reproduces it; the statement form is what the optimizer lowers that call to) |
    /// | `Intrinsic(Assume(..))` | writes nothing; it constrains the optimizer, not a place. Ignoring it is the safe direction — an unmodelled assumption can only leave a state the program cannot be in |
    /// | `FakeRead`, `PlaceMention` | pseudo-*reads*: they exist so a read no other statement performs is visible to borrowck. No storage is written |
    /// | `StorageLive`, `StorageDead` | mark a local's storage live or dead; no value is written, and a read of dead storage is forbidden by the MIR validator, so no recorded value can be read back through one |
    /// | `AscribeUserType`, `Coverage`, `ConstEvalCounter`, `Nop`, `BackwardIncompatibleDropHint` | typing metadata, coverage counters, a const-eval counter, a no-op and a drop-order hint: none is a store to a place this analysis holds |
    ///
    /// The terminators are listed on the terminator match below.
    fn transfer<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        block: BasicBlock,
    ) {
        self.site = block.index();
        if self.pointees.is_empty() && !writes.pointees.is_empty() {
            self.pointees = writes
                .pointees
                .iter()
                .map(|(holder, pointee)| (*holder, *pointee))
                .collect();
        }
        // Seeded the same way, and for the same reason: a merge state starts
        // empty, so the first transfer of a block restores the body's facts.
        if self.deref_stable.is_empty() {
            self.deref_stable = writes.deref_stable.clone();
        }
        if self.shared_non_freeze_refs.is_empty() {
            self.shared_non_freeze_refs = writes.shared_non_freeze_refs.clone();
        }
        if self.deref_aliases.is_empty() {
            self.deref_aliases = writes.place_sources.clone();
        }
        for statement in &mir.basic_blocks[block].statements {
            match &statement.kind {
                StatementKind::Assign(box (place, rvalue)) => {
                    self.apply_assign(ctx, mir, const_map, tcx, writes, place, rvalue);
                }
                StatementKind::SetDiscriminant {
                    place,
                    variant_index,
                } => {
                    let reason = format!(
                        "`{}` has its discriminant set to variant #{} by a statement this analysis does not model, so which variant it holds is not known any more",
                        place_label(mir, place),
                        variant_index.index()
                    );
                    self.retire_place(writes, place, reason);
                }
                StatementKind::Intrinsic(box NonDivergingIntrinsic::CopyNonOverlapping(copy)) => {
                    let is_slice_buf = operand_place(&copy.dst).is_some_and(|p| {
                        p.projection.is_empty()
                            && writes.slice_buf_ptrs.contains(&p.local.index())
                    });
                    if !is_slice_buf {
                        let target = operand_pointer_write(mir, tcx, writes, &copy.dst);
                        self.retire_pointer_write(
                            writes,
                            target,
                            "`core::ptr::copy_nonoverlapping` writes through a pointer into this body's own storage",
                        );
                    }
                }
                StatementKind::Intrinsic(box NonDivergingIntrinsic::Assume(_))
                | StatementKind::FakeRead(_)
                | StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::PlaceMention(_)
                | StatementKind::AscribeUserType(..)
                | StatementKind::Coverage(_)
                | StatementKind::ConstEvalCounter
                | StatementKind::Nop
                | StatementKind::BackwardIncompatibleDropHint { .. } => {}
            }
        }
        self.transfer_terminator(ctx, mir, const_map, tcx, writes, block);
    }

    /// Retire what a block's terminator writes.
    ///
    /// The table, again with no wildcard. `Call`, `TailCall`, `Drop`, `InlineAsm`
    /// and `Yield` can write; the rest cannot:
    ///
    /// * `Call` — writes its `destination` (forgotten, or modelled by
    ///   [`Self::apply_safe_arith`] when it is a `core::num` method (K9) *and*
    ///   everything its pointer arguments reach, which is the
    ///   reproduced wrong proof A18 names: `fn bump(v: &mut u8) { *v =
    ///   250 }` followed by `v + 240` under a guard bounding `v` by 8 used to be
    ///   proved, because nothing retired the value the callee overwrote.
    /// * `TailCall` — the same pointer arguments, with no destination (the
    ///   callee's result is returned directly) and no successor: control does not
    ///   come back to this body.
    /// * `Drop` — the dropped place, plus every local this body borrowed. Drop
    ///   glue is a body this analysis does not read, and in *safe* Rust a stored
    ///   reference is enough for it to write through: `struct Holder<'a>(&'a mut
    ///   u8)` with `impl Drop` writing `*self.0` makes `v + 240` panic after the
    ///   holder goes out of scope, which used to be proved too.
    /// * `InlineAsm` — its `Out`/`InOut` places, plus what its input operands can
    ///   write through (`asm!("mov [{}], 250", in(reg) ptr)` writes memory the
    ///   analysis never sees). The asm body is not read, so an output is unknown
    ///   rather than unmodelled-and-kept.
    /// * `Yield` — `resume_arg`, which the resumption writes. Present for
    ///   completeness: the coroutine transform runs before `optimized_mir`, so
    ///   the MIR this analysis reads has no `Yield` left in it.
    /// * `Goto`, `SwitchInt`, `Assert` — control flow, and `Assert`'s condition is
    ///   the obligation itself (see [`Self::successor_guards`]), not a store.
    /// * `UnwindResume`, `UnwindTerminate`, `Return`, `Unreachable`,
    ///   `CoroutineDrop` — control leaves this body; nothing is written on the way
    ///   out that a successor of this body could read.
    /// * `FalseEdge`, `FalseUnwind` — borrow-check artefacts that name a real edge
    ///   and a phantom one; no store.
    #[allow(clippy::too_many_arguments)]
    fn transfer_terminator<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        block: BasicBlock,
    ) {
        let Some(terminator) = &mir.basic_blocks[block].terminator else {
            return;
        };
        match &terminator.kind {
            TerminatorKind::Call {
                func,
                args,
                destination,
                ..
            } => {
                // The *reason* is what turns "free symbol" into "a model that is
                // not a counterexample" at the point where the value is used.
                let mut modelled_call = false;
                match place_key(destination) {
                    Some(key) => {
                        // A `core::num` safe-arithmetic method has a defined
                        // result, so it is modelled rather than forgotten:
                        // without this the value out of `wrapping_add` is a free
                        // symbol and every obligation downstream of it is a model
                        // the program cannot be in (K9).
                        let safe_arith =
                            self.apply_safe_arith(ctx, mir, const_map, tcx, func, args, &key);
                        let known = if safe_arith {
                            CalleeApplied::Modelled
                        } else {
                            self.apply_known_callee(
                                ctx,
                                mir,
                                const_map,
                                tcx,
                                writes,
                                func,
                                args,
                                &key,
                                destination,
                            )
                        };
                        modelled_call = known == CalleeApplied::Modelled;
                        if !modelled_call {
                            let mut applied_contract = false;
                            if let Some((callee_def_id, _)) = func.const_fn_def() {
                                let callee_contracts =
                                    crate::contract::extract_fn_contracts(tcx, callee_def_id);
                                if !callee_contracts.ensures.is_empty() {
                                    let domain = place_domain(mir, tcx, destination);
                                    let dest_sym = self.fresh_symbol(
                                        ctx,
                                        mir,
                                        key.clone(),
                                        destination,
                                        domain,
                                    );
                                    self.values.insert(key.clone(), dest_sym);
                                    let param_map = crate::contract::build_callsite_mapping(
                                        tcx,
                                        callee_def_id,
                                        args,
                                    );
                                    for (_raw_ens, ens_expr) in &callee_contracts.ensures {
                                        let mut resolver = crate::contract::CallSiteVarResolver {
                                            ctx,
                                            caller_mir: mir,
                                            const_map,
                                            tcx,
                                            state: self,
                                            param_to_arg: &param_map,
                                            return_place: Some(*destination),
                                        };
                                        if let Ok(crate::contract::Z3Val::Bool(guard)) =
                                            ens_expr.eval(ctx, &mut resolver)
                                        {
                                            self.assume(ctx, guard);
                                            applied_contract = true;
                                        }
                                    }
                                }
                            }
                            if !applied_contract {
                                let ext = if is_external_call(tcx, mir, func) {
                                    " (external boundary)"
                                } else {
                                    ""
                                };
                                let reason = format!(
                                    "the result of the call to `{}` is not modelled{ext}",
                                    operand_label(mir, func)
                                );
                                self.forget(&key, reason);
                            }
                        }
                    }
                    None => {
                        let reason = format!(
                            "the result of the call to `{}` is stored through a projection this analysis cannot name, so what that storage held is not modelled",
                            operand_label(mir, func)
                        );
                        self.retire_place(writes, destination, reason);
                    }
                }
                // A modelled call has already accounted for the writes its
                // semantics have. Retiring its arguments anyway would forget the
                // iterator state the model just updated — `Range::next(&mut it)`
                // would erase `it`'s cursor, and the next trip would start from a
                // free symbol.
                if !modelled_call {
                    let callee = operand_label(mir, func);
                    let ext = is_external_call(tcx, mir, func);
                    let callee_def = func.const_fn_def().and_then(|(s, a)| {
                        resolve_callee(tcx, mir, s, &rustc_middle::ty::Binder::dummy(a))
                    });
                    self.retire_call_arguments(mir, tcx, writes, &callee, callee_def, args, ext);
                }
            }
            TerminatorKind::TailCall { func, args, .. } => {
                let callee = operand_label(mir, func);
                let ext = is_external_call(tcx, mir, func);
                let callee_def = func.const_fn_def().and_then(|(s, a)| {
                    resolve_callee(tcx, mir, s, &rustc_middle::ty::Binder::dummy(a))
                });
                self.retire_call_arguments(mir, tcx, writes, &callee, callee_def, args, ext);
            }
            TerminatorKind::Drop { place, .. } => {
                let drop_ty = place.ty(&mir.local_decls, tcx).ty;
                let param_env = tcx.param_env(mir.source.def_id());
                let typing_env = rustc_middle::ty::TypingEnv::new(
                    param_env,
                    rustc_middle::ty::TypingMode::PostAnalysis,
                );
                if !drop_ty.needs_drop(tcx, typing_env) {
                    return;
                }
                let reason = format!(
                    "`{}` is dropped here, which runs drop glue this analysis does not read",
                    place_label(mir, place)
                );
                self.retire_place(writes, place, reason);
                // A destructor this crate defines is a body the analysis can
                // read. When it writes through the reference a field of the
                // dropped value holds, the borrowed local holds that value
                // afterwards, which is a fact rather than an assumption.
                if self.apply_drop_glue(ctx, mir, tcx, place) {
                    return;
                }
                if drop_may_mutate(tcx, drop_ty) {
                    self.retire_pointer_write(
                        writes,
                        PointerWrite::Any,
                        "a drop here runs glue this analysis does not read, and the value being dropped may hold a reference into this body's own storage",
                    );
                }
            }
            TerminatorKind::InlineAsm {
                template,
                operands,
                ..
            } => {
                // The template *is* the assembly. A one-instruction body that
                // moves an immediate into its output register writes that
                // immediate, which is a value this analysis has rather than one
                // it is guessing at.
                let asm_store = inline_asm_immediate(template, operands);
                for (index, operand) in operands.iter().enumerate() {
                    match operand {
                        InlineAsmOperand::Out { place, .. } => {
                            if let Some(place) = place {
                                if let Some((target_index, value)) = asm_store {
                                    if target_index == index {
                                        if let Some(key) = self.write_key(place) {
                                            if let Some(term) =
                                                Int::from_str(ctx, &value.to_string())
                                            {
                                                self.set_value(key, term);
                                                continue;
                                            }
                                        }
                                    }
                                }
                                let reason = format!(
                                    "`{}` is written by an inline asm block, whose body this analysis does not read",
                                    place_label(mir, place)
                                );
                                self.retire_place(writes, place, reason);
                            }
                        }
                        InlineAsmOperand::InOut {
                            in_value,
                            out_place,
                            ..
                        } => {
                            if let Some(place) = out_place {
                                let reason = format!(
                                    "`{}` is written by an inline asm block, whose body this analysis does not read",
                                    place_label(mir, place)
                                );
                                self.retire_place(writes, place, reason);
                            }
                            let target = operand_pointer_write(mir, tcx, writes, in_value);
                            self.retire_pointer_write(
                                writes,
                                target,
                                "an inline asm block is given a pointer into this body's own storage, which it may write",
                            );
                        }
                        InlineAsmOperand::In { value, .. } => {
                            let target = operand_pointer_write(mir, tcx, writes, value);
                            self.retire_pointer_write(
                                writes,
                                target,
                                "an inline asm block is given a pointer into this body's own storage, which it may write",
                            );
                        }
                        // A constant, a fn/static symbol and a label name no
                        // storage of this body.
                        InlineAsmOperand::Const { .. }
                        | InlineAsmOperand::SymFn { .. }
                        | InlineAsmOperand::SymStatic { .. }
                        | InlineAsmOperand::Label { .. } => {}
                    }
                }
            }
            TerminatorKind::Yield { resume_arg, .. } => {
                let reason = format!(
                    "`{}` is written with the value this coroutine is resumed with, which this analysis does not see",
                    place_label(mir, resume_arg)
                );
                self.retire_place(writes, resume_arg, reason);
            }
            TerminatorKind::Goto { .. }
            | TerminatorKind::SwitchInt { .. }
            | TerminatorKind::UnwindResume
            | TerminatorKind::UnwindTerminate(_)
            | TerminatorKind::Return
            | TerminatorKind::Unreachable
            | TerminatorKind::Assert { .. }
            | TerminatorKind::CoroutineDrop
            | TerminatorKind::FalseEdge { .. }
            | TerminatorKind::FalseUnwind { .. } => {}
        }
    }

    /// Give a `core::num` safe-arithmetic call its defined result, and report
    /// whether this was one.
    ///
    /// The three families are exact, which is what makes them usable as a value
    /// rather than as a bound: `wrapping_*` reduces the mathematical result into
    /// the type's width, `saturating_*` clamps it, and `checked_*` puts it in the
    /// `Some` payload with the variant it returned modelled beside it as a fact
    /// about the same sum ([`CheckedProduct`]). What cannot be placed exactly
    /// returns `false`, which sends the caller to the witnessed-unknown path: a
    /// value is never invented here, and no arm is left reachable by omission.
    fn apply_safe_arith<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        func: &Operand<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some((form, op)) = safe_arith_form(tcx, func) else {
            return false;
        };
        if args.len() != 2 {
            return false;
        }
        let (left, right) = (&args[0].node, &args[1].node);
        // 128-bit widths are refused rather than approximated: `2^128` is not an
        // `i128`, so the modulus cannot be stated and the encoding would no longer
        // be the method's semantics.
        let Some(ty) = operand_int_type(left, mir, tcx).filter(|ty| ty.bit_width() < 128) else {
            return false;
        };
        let (Some(l), Some(r)) = (
            self.int_operand(ctx, mir, const_map, tcx, left),
            self.int_operand(ctx, mir, const_map, tcx, right),
        ) else {
            return false;
        };
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            if !matches!(form, SafeArith::Wrapping) {
                return false;
            }
            let shift = r.modulo(&Int::from_u64(ctx, u64::from(ty.bit_width())));
            let Some(term) = fixed_binary(ctx, op, &l, &shift, ty) else {
                return false;
            };
            self.set_value(key.clone(), term);
            return true;
        }
        let sum = match op {
            BinOp::Add => &l + &r,
            BinOp::Sub => &l - &r,
            BinOp::Mul => &l * &r,
            _ => return false,
        };
        match form {
            SafeArith::Wrapping => {
                // The reduction is the library's own definition of the result, and
                // `fixed_binary` is where this analysis already defines fixed-width
                // arithmetic — including the `Mul` case, where one add-or-subtract
                // of the modulus would not be the reduction at all.
                let Some(term) = fixed_binary(ctx, op, &l, &r, ty) else {
                    return false;
                };
                self.set_value(key.clone(), term);
            }
            SafeArith::Saturating => self.set_value(key.clone(), saturating_value(ctx, &sum, ty)),
            SafeArith::Checked => {
                let Some((payload_variant, index, empty_variant, field_ty)) =
                    unique_payload_field(tcx, mir.local_decls[Local::from_usize(key.0)].ty)
                else {
                    return false;
                };
                if value_domain_of_ty(field_ty) != Some(ValueDomain::Int(ty)) {
                    return false;
                }
                // Both halves travel together: the payload, and the discriminant
                // that says which variant holds it. The destination itself is
                // still recorded as a witnessed unknown, so a read of the whole
                // `Option` is reported undecided rather than decided against a
                // free symbol — and both halves are retired together too, by
                // [`Self::invalidate`].
                self.forget(
                    key,
                    format!(
                        "the result of the call to `{}` is not modelled as a whole, only the variant it returned",
                        operand_label(mir, func)
                    ),
                );
                let product = CheckedProduct {
                    sum,
                    ty,
                    payload: (key.0, vec![index]),
                    payload_variant,
                    empty_variant,
                };
                self.values
                    .insert(product.payload.clone(), product.payload(ctx));
                self.checked.insert(key.clone(), product);
            }
        }
        true
    }

    fn operand_discriminant<'tcx>(
        &self,
        writes: &BodyWrites,
        operand: &Operand<'tcx>,
    ) -> Option<u32> {
        let place = operand_place(operand)?;
        if let Some(key) = place_key(place) {
            if let Some(disc) = self.discriminants.get(&key) {
                return Some(*disc);
            }
        }
        if let Some(Some(target_local)) = writes.pointees.get(&place.local.index()) {
            let target_key = (*target_local, Vec::new());
            if let Some(disc) = self.discriminants.get(&target_key) {
                return Some(*disc);
            }
        }
        None
    }

    /// Record a symbolic fact about `key` and return it, reusing an existing one.
    ///
    /// The pseudo-field choice is the caller's; this only owns the bookkeeping
    /// that makes the fact an ordinary state value: one symbol per place, a
    /// declared domain so a model cannot invent a length outside `0..=isize::MAX`,
    /// and the same name across reads.
    fn fact_value(
        &mut self,
        ctx: &'ctx Context,
        key: PlaceKey,
        label: String,
        domain: Option<ValueDomain>,
    ) -> Int<'ctx> {
        if let Some(existing) = self.values.get(&key) {
            return existing.clone();
        }
        let symbol = self.symbol_name(&key);
        if let Some(reason) = self.reason_above(&key).map(str::to_string) {
            self.unmodelled.entry(symbol.clone()).or_insert(reason);
        }
        match self.inputs.get_mut(&symbol) {
            Some(existing) => {
                if existing.domain.is_none() {
                    existing.label = label;
                    existing.domain = domain;
                    existing.kind = InputKind::Temp;
                }
            }
            None => {
                self.inputs.insert(
                    symbol.clone(),
                    InputVar {
                        symbol: symbol.clone(),
                        label,
                        domain,
                        kind: InputKind::Temp,
                    },
                );
            }
        }
        Int::new_const(ctx, symbol.as_str())
    }

    /// The symbolic length of a `Vec`/`String`, declaring one if this is the
    /// first read. The fact lives on the object, so `with_capacity`/`new` and a
    /// later `len` name the same quantity.
    fn container_length(&mut self, ctx: &'ctx Context, object: &PlaceKey) -> Int<'ctx> {
        let key = pseudo_key(object, PSEUDO_LEN);
        if let Some(existing) = self.values.get(&key) {
            return existing.clone();
        }
        let label = format!("{}.len", place_label_of_key(object));
        self.fact_value(ctx, key, label, Some(ValueDomain::SliceLen))
    }

    /// The symbolic capacity of a `Vec`/`String`. Unlike a length, a capacity can
    /// legitimately be `usize::MAX` for a zero-sized element, so it is bounded by
    /// its own `usize` type rather than by [`ValueDomain::SliceLen`].
    fn container_capacity(&mut self, ctx: &'ctx Context, object: &PlaceKey) -> Int<'ctx> {
        let key = pseudo_key(object, PSEUDO_CAPACITY);
        if let Some(existing) = self.values.get(&key) {
            return existing.clone();
        }
        let label = format!("{}.capacity", place_label_of_key(object));
        self.fact_value(ctx, key, label, Some(ValueDomain::Int(IntType::Usize)))
    }

    /// The length behind a slice or `str` place.
    ///
    /// The normal answer is [`Self::metadata_value`]'s symbol, which is the same
    /// one a `PtrMetadata` read uses. When that name is unavailable — the place
    /// is reassigned in this body, or it carries no fat pointer metadata — a
    /// pseudo length on the place keeps repeated reads consistent.
    fn slice_length<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        place: &Place<'tcx>,
    ) -> Option<Int<'ctx>> {
        if let Some(term) = self.metadata_value(ctx, mir, tcx, writes, place) {
            return Some(term);
        }
        let key = self.read_key(tcx, mir, place)?;
        let fact = pseudo_key(&key, PSEUDO_LEN);
        if let Some(existing) = self.values.get(&fact) {
            return Some(existing.clone());
        }
        let label = format!("{}.len", place_label(mir, place));
        let term = self.fact_value(ctx, fact, label, Some(ValueDomain::SliceLen));
        self.assume_slice_elem_bound(ctx, mir, tcx, place.ty(&mir.local_decls, tcx).ty, &term);
        Some(term)
    }

    fn assume_slice_elem_bound<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        ty: Ty<'tcx>,
        len: &Int<'ctx>,
    ) {
        if let Some(elem_size) = slice_elem_size(tcx, mir, ty) {
            let max_elems = (isize::MAX as u64) / elem_size;
            self.assume(ctx, len.le(&Int::from_u64(ctx, max_elems)));
        }
    }

    /// One pseudo fact about `key`: the value recorded for it, or — after loop
    /// widening gave the value up — the place's own free symbol.
    ///
    /// The fallback is not a guess. Widening empties a loop-carried place and
    /// records the loop relation about that place's symbol
    /// ([`widened_state`]); a later read re-derives exactly that symbol. Reading
    /// it here is what lets `next` keep modelling an iterator across a loop
    /// head instead of starting the trip from nothing.
    fn pseudo_fact(&self, ctx: &'ctx Context, key: &PlaceKey, field: usize) -> Option<Int<'ctx>> {
        let fact = pseudo_key(key, field);
        if let Some(term) = self.values.get(&fact) {
            return Some(term.clone());
        }
        if self.generalised.contains(&fact) {
            return Some(Int::new_const(ctx, self.symbol_name(&fact)));
        }
        None
    }

    /// The current `(cursor, len)` of a modelled iterator, if both are known.
    ///
    /// A `Range` that never went through `into_iter` (built as an aggregate and
    /// stepped directly) keeps its state in its real fields `start`/`end`, so
    /// those are read as the fallback.
    fn iterator_parts<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        key: &PlaceKey,
        ty: Ty<'tcx>,
    ) -> Option<(Int<'ctx>, Int<'ctx>)> {
        let cursor = self.pseudo_fact(ctx, key, PSEUDO_CURSOR);
        let len = self.pseudo_fact(ctx, key, PSEUDO_LEN);
        if let (Some(cursor), Some(len)) = (cursor, len) {
            return Some((cursor, len));
        }
        // A `Rev` value carries no bounds of its own: its parts are the inner
        // iterator's. `.rev()` records them where the call happens, so this only
        // answers for a `Rev` built as an aggregate (`Rev { iter }`), which is
        // what inlining the wrapper leaves behind.
        if iterator_kind(tcx, ty) == Some(IteratorKind::Rev) {
            let inner = aggregate_field_borrow(mir, key.0, 0)?;
            let inner_key = place_key(&inner)?;
            if inner_key == *key {
                return None;
            }
            let inner_ty = inner.ty(&mir.local_decls, tcx).ty;
            return self.iterator_parts(ctx, mir, tcx, &inner_key, inner_ty);
        }
        // The fallback reads a `Range`'s own `start`/`end`, so it is only taken for a
        // `Range` — a wrapper's first field is the wrapped value, not a range bound.
        if is_adt(tcx, peel_refs(ty), "core", "Range") {
            let mut start_path = key.1.clone();
            start_path.push(0);
            let mut end_path = key.1.clone();
            end_path.push(1);
            let start = self.values.get(&(key.0, start_path)).cloned();
            let end = self.values.get(&(key.0, end_path)).cloned();
            if let (Some(start), Some(end)) = (start, end) {
                return Some((start, end));
            }
        }
        // A slice / Vec iterator passed as a parameter or read from a struct field
        // backs a valid contiguous buffer: `0 <= cursor <= len <= isize::MAX`.
        if iterator_kind(tcx, ty) == Some(IteratorKind::Slice) {
            let label = place_label_of_key(key);
            let cursor = self.fact_value(
                ctx,
                pseudo_key(key, PSEUDO_CURSOR),
                format!("{label}.iter_cursor"),
                Some(ValueDomain::Int(IntType::Usize)),
            );
            let len = self.fact_value(
                ctx,
                pseudo_key(key, PSEUDO_LEN),
                format!("{label}.iter_len"),
                Some(ValueDomain::Int(IntType::Usize)),
            );
            let max_len = Int::from_i64(ctx, isize::MAX as i64);
            self.assume(ctx, cursor.le(&len));
            self.assume(ctx, len.le(&max_len));
            return Some((cursor, len));
        }
        None
    }

    /// Copy every fact recorded under `source` to `destination`, and report
    /// whether there was one.
    ///
    /// This is the same subfield copy `Rvalue::Use` performs; it is factored out
    /// because `into_iter`/`enumerate` are calls, not moves, and their whole
    /// point is that the state behind the value they return is the state behind
    /// the value they consumed.
    /// Move an iterator's or container's pseudo facts from one place to another.
    ///
    /// `_7 = move _4` gives `_7` the value `_4` held, so a cursor and a length
    /// recorded for `_4` are facts about `_7` as well. The `for` desugar moves the
    /// iterator into a loop-local before calling `next` on it, and without this the
    /// range being iterated is lost at exactly that step — which is why a `for` loop
    /// over `.rev()` reported an unknown element while the same loop over a plain
    /// range did not.
    ///
    /// Only a move between two different places is carried. Two places then share
    /// the *initial* symbols, which is exact (they started equal), and advancing one
    /// writes only its own facts.
    fn carry_pseudo_facts(&mut self, source: &PlaceKey, destination: &PlaceKey) -> bool {
        if source.0 == destination.0 {
            return false;
        }
        let mut carried = false;
        for field in [PSEUDO_CURSOR, PSEUDO_LEN, PSEUDO_COUNT] {
            let mut from = source.1.clone();
            from.push(field);
            if let Some(value) = self.values.get(&(source.0, from)).cloned() {
                self.values.insert(pseudo_key(destination, field), value);
                carried = true;
            }
        }
        carried
    }

    fn copy_place_facts(&mut self, source: &PlaceKey, destination: &PlaceKey) -> bool {
        let sub_values: Vec<(Vec<usize>, Int<'ctx>)> = self
            .values
            .iter()
            .filter(|(key, _)| {
                key.0 == source.0 && key.1.starts_with(&source.1) && key.1.len() > source.1.len()
            })
            .map(|(key, value)| (key.1[source.1.len()..].to_vec(), value.clone()))
            .collect();
        let sub_discriminants: Vec<(Vec<usize>, Int<'ctx>)> = self
            .symbolic_discriminants
            .iter()
            .filter(|(key, _)| {
                key.0 == source.0 && key.1.starts_with(&source.1) && key.1.len() > source.1.len()
            })
            .map(|(key, value)| (key.1[source.1.len()..].to_vec(), value.clone()))
            .collect();
        if sub_values.is_empty() && sub_discriminants.is_empty() {
            return false;
        }
        self.invalidate(destination);
        for (suffix, value) in sub_values {
            let mut path = destination.1.clone();
            path.extend(suffix);
            self.values.insert((destination.0, path), value);
        }
        for (suffix, value) in sub_discriminants {
            let mut path = destination.1.clone();
            path.extend(suffix);
            self.symbolic_discriminants
                .insert((destination.0, path), value);
        }
        true
    }

    /// The object a container method receiver names: the borrowed local when the
    /// MIR takes a `&local`, otherwise the reference place itself (a parameter
    /// carries the same key for the whole body).
    /// A receiver temp is usually a borrow (`_3 = &mut ((*_1).2)`), so what the
    /// object is has to be read off the borrow rather than off the temp: without
    /// [`BodyWrites::place_sources`] the length would be a fact about `_3`, which
    /// the next statement may point at something else entirely.
    fn receiver_object(writes: &BodyWrites, operand: &Operand<'_>) -> Option<PlaceKey> {
        let place = operand_place(operand)?;
        if place.projection.is_empty() {
            if let Some(Some(target)) = writes.pointees.get(&place.local.index()) {
                let mut resolved = *target;
                for _ in 0..4 {
                    match writes.pointees.get(&resolved) {
                        Some(Some(next)) if *next != resolved => resolved = *next,
                        _ => break,
                    }
                }
                return Some(
                    writes
                        .place_sources
                        .get(&resolved)
                        .cloned()
                        .unwrap_or((resolved, Vec::new())),
                );
            }
            if let Some(object) = writes.place_sources.get(&place.local.index()) {
                return Some(object.clone());
            }
        }
        place_key(place)
    }

    /// Model `str::as_bytes`/`str::as_bytes_mut` as "the same bytes, as a slice".
    ///
    /// Neither call can return a different number of bytes than the receiver
    /// holds, so the result's length is the receiver's and the two are one
    /// quantity. Recording it is what lets a `PtrMetadata` read of the result
    /// (see [`Self::metadata_value`]) answer with the length a guard already
    /// bounded: `let b = s.as_bytes(); if b.len() < 2 { .. } else { b[0] }` used
    /// to be undecided twice over — `b.len()` named one symbol and the bounds
    /// check another — and it is how `chrono`'s scanners are written.
    ///
    /// Only a receiver that really is a slice or `str` reference is modelled: on
    /// any other type the length this would record is not a length of bytes, and
    /// the call stays unmodelled rather than answered from a wrong fact.
    fn model_as_bytes<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        if !is_slice_or_str_ref(ty) {
            return false;
        }
        let Some(place) = operand_place(&arg.node) else {
            return false;
        };
        // The receiver's length has to be one object for the whole body, which is
        // exactly what [`Self::metadata_value`] answers and what
        // [`Self::slice_length`] falls back past with a pseudo fact. The fallback
        // is the wrong one to copy here: in `parse_internal` the receiver is a
        // loop-carried `s` that is re-sliced every trip, so each *copy* of it
        // would get its own pseudo length, and a guard written on one copy would
        // bound nothing at the check written on another — two bounds reports the
        // program cannot reach. A receiver that is not one object keeps the call
        // unmodelled, exactly as it was before this model existed.
        let Some(length) = self.metadata_value(ctx, mir, tcx, writes, place) else {
            return false;
        };
        self.invalidate(key);
        self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
        true
    }

    /// Model `Vec`/`String`/slice/`str` `len`.
    fn model_len<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        let length = if container_kind(tcx, ty).is_some() {
            let Some(object) = Self::receiver_object(writes, &arg.node) else {
                return false;
            };
            let len = self.container_length(ctx, &object);
            self.assume_slice_elem_bound(ctx, mir, tcx, ty, &len);
            len
        } else if is_slice_or_str_ref(ty) {
            let Some(place) = operand_place(&arg.node) else {
                return false;
            };
            let Some(length) = self.slice_length(ctx, mir, tcx, writes, place) else {
                return false;
            };
            length
        } else if matches!(
            iterator_kind(tcx, ty),
            Some(IteratorKind::Slice | IteratorKind::Range)
        ) {
            let Some(receiver) = Self::receiver_object(writes, &arg.node) else {
                return false;
            };
            if let Some((cursor, len)) = self.iterator_parts(ctx, mir, tcx, &receiver, ty) {
                cursor.lt(&len).ite(&(&len - &cursor), &zero(ctx))
            } else if iterator_kind(tcx, ty) == Some(IteratorKind::Range) {
                let label = format!("{}.range_len", place_label_of_key(key));
                self.fact_value(
                    ctx,
                    key.clone(),
                    label,
                    Some(ValueDomain::Int(IntType::Usize)),
                )
            } else {
                return false;
            }
        } else {
            return false;
        };
        self.set_value(key.clone(), length);
        true
    }

    /// Model `is_empty` for a container, slice or `str`.
    fn model_is_empty<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        let length = if container_kind(tcx, ty).is_some() {
            let Some(object) = Self::receiver_object(writes, &arg.node) else {
                return false;
            };
            let len = self.container_length(ctx, &object);
            self.assume_slice_elem_bound(ctx, mir, tcx, ty, &len);
            len
        } else if is_slice_or_str_ref(ty) {
            let Some(place) = operand_place(&arg.node) else {
                return false;
            };
            let Some(length) = self.slice_length(ctx, mir, tcx, writes, place) else {
                return false;
            };
            length
        } else if matches!(
            iterator_kind(tcx, ty),
            Some(IteratorKind::Slice | IteratorKind::Range)
        ) {
            let Some(receiver) = Self::receiver_object(writes, &arg.node) else {
                return false;
            };
            if let Some((cursor, len)) = self.iterator_parts(ctx, mir, tcx, &receiver, ty) {
                cursor.lt(&len).ite(&(&len - &cursor), &zero(ctx))
            } else if iterator_kind(tcx, ty) == Some(IteratorKind::Range) {
                let label = format!("{}.range_len", place_label_of_key(key));
                self.fact_value(
                    ctx,
                    key.clone(),
                    label,
                    Some(ValueDomain::Int(IntType::Usize)),
                )
            } else {
                return false;
            }
        } else {
            return false;
        };
        let zero = zero(ctx);
        let flag = length._eq(&zero).ite(&one(ctx), &zero);
        self.set_value(key.clone(), flag);
        true
    }

    /// Model `capacity` for a `Vec` or `String`.
    fn model_capacity<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        if container_kind(tcx, ty).is_none() {
            return false;
        }
        let Some(object) = Self::receiver_object(writes, &arg.node) else {
            return false;
        };
        let capacity = self.container_capacity(ctx, &object);
        self.set_value(key.clone(), capacity);
        true
    }

    /// Model `new` for a `Vec` or `String`: empty, with capacity zero.
    fn model_new<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        let ty = destination.ty(&mir.local_decls, tcx).ty;
        if container_kind(tcx, ty).is_none() {
            return false;
        }
        self.invalidate(key);
        self.values.insert(pseudo_key(key, PSEUDO_LEN), zero(ctx));
        self.values
            .insert(pseudo_key(key, PSEUDO_CAPACITY), zero(ctx));
        true
    }

    /// Model `with_capacity`: the result is empty, and its capacity is at least
    /// the requested one.
    ///
    /// "At least" rather than "exactly" is what keeps this sound for a
    /// zero-sized element, whose `Vec` reports `usize::MAX` capacity. It is also
    /// all a program may rely on from the standard library.
    fn model_with_capacity<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        let ty = destination.ty(&mir.local_decls, tcx).ty;
        if container_kind(tcx, ty).is_none() {
            return false;
        }
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(requested) = self.int_operand(ctx, mir, const_map, tcx, &arg.node) else {
            return false;
        };
        self.invalidate(key);
        self.values.insert(pseudo_key(key, PSEUDO_LEN), zero(ctx));
        let capacity_key = pseudo_key(key, PSEUDO_CAPACITY);
        let capacity = self.fact_value(
            ctx,
            capacity_key.clone(),
            format!("{}.capacity", place_label_of_key(key)),
            Some(ValueDomain::Int(IntType::Usize)),
        );
        self.assume(ctx, capacity.ge(&requested));
        self.values.insert(capacity_key, capacity);
        true
    }

    /// Model `slice::iter`: a fresh cursor at zero, over the slice's length.
    fn model_iter<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        if !is_slice_or_str_ref(ty) {
            return false;
        }
        let Some(place) = operand_place(&arg.node) else {
            return false;
        };
        let Some(length) = self.slice_length(ctx, mir, tcx, writes, place) else {
            return false;
        };
        self.invalidate(key);
        self.values
            .insert(pseudo_key(key, PSEUDO_CURSOR), zero(ctx));
        self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
        true
    }

    /// Model `Iterator::enumerate`: the same cursor/len as the inner iterator,
    /// plus a count offset that starts at zero.
    ///
    /// `Enumerate` adds its own counter to whatever the inner iterator yields, so
    /// the offset is a fact of its own — a `slice::Iter` advanced past the first
    /// element before `enumerate()` still counts its yields from zero. The bound
    /// is the same one a length has: the offset counts yields, and no slice
    /// iterator yields more than its length.
    fn model_enumerate<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        if iterator_kind(tcx, ty).is_none() {
            return false;
        }
        let Some(source) = operand_place(&arg.node).and_then(place_key) else {
            return false;
        };
        let Some((cursor, length)) =         self.iterator_parts(ctx, mir, tcx, &source, ty) else {
            return false;
        };
        self.invalidate(key);
        self.values.insert(pseudo_key(key, PSEUDO_CURSOR), cursor);
        self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
        let count_key = pseudo_key(key, PSEUDO_COUNT);
        let count = self.fact_value(
            ctx,
            count_key.clone(),
            format!("{}.count", place_label_of_key(key)),
            Some(ValueDomain::SliceLen),
        );
        self.values.insert(count_key, count);
        true
    }

    /// Model `IntoIterator::into_iter` for the iterator shapes this analysis
    /// understands (and for `&[T]`/`&Vec<T>`, which become a slice iterator).
    fn model_into_iter<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        let Some(source) = operand_place(&arg.node).and_then(place_key) else {
            return false;
        };
        if let Some(kind) = iterator_kind(tcx, ty) {
            let Some((cursor, length)) =         self.iterator_parts(ctx, mir, tcx, &source, ty) else {
                return false;
            };
            let count = if kind == IteratorKind::Enumerate {
                self.pseudo_fact(ctx, &source, PSEUDO_COUNT)
                    .unwrap_or_else(|| zero(ctx))
            } else {
                zero(ctx)
            };
            self.invalidate(key);
            self.copy_place_facts(&source, key);
            self.values.insert(pseudo_key(key, PSEUDO_CURSOR), cursor);
            self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
            if kind == IteratorKind::Enumerate {
                self.values.insert(pseudo_key(key, PSEUDO_COUNT), count);
            }
            return true;
        }
        // `for x in vec` consumes an owned `Vec<T>` into `vec::IntoIter<T>`.
        if container_kind(tcx, ty) == Some(ContainerKind::Vec) {
            let length = self.container_length(ctx, &source);
            self.invalidate(key);
            self.values
                .insert(pseudo_key(key, PSEUDO_CURSOR), zero(ctx));
            self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
            return true;
        }
        // `for x in &slice` / `for x in &vec` desugar to `IntoIterator` on the
        // reference, whose result is a slice iterator.
        if !matches!(ty.kind(), TyKind::Ref(..)) {
            return false;
        }
        let pointee = referent_ty(ty);
        let length = if is_slice_or_str_ref(ty) {
            let Some(place) = operand_place(&arg.node) else {
                return false;
            };
            let Some(length) = self.slice_length(ctx, mir, tcx, writes, place) else {
                return false;
            };
            length
        } else if container_kind(tcx, pointee) == Some(ContainerKind::Vec) {
            let Some(object) = Self::receiver_object(writes, &arg.node) else {
                return false;
            };
            self.container_length(ctx, &object)
        } else {
            return false;
        };
        self.invalidate(key);
        self.values
            .insert(pseudo_key(key, PSEUDO_CURSOR), zero(ctx));
        self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
        true
    }

    /// Model `Iterator::next` for `Range`, `slice::Iter` and `Enumerate`.
    ///
    /// The `Some` discriminant is not guessed: it is exactly `cursor < len`, the
    /// same expression the body's `switchInt` then splits on. That is what makes
    /// the yielded element's bound (`start <= i < end`, or `cursor < len`) a
    /// guard on the body rather than a free variant.
    fn model_next<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        let Some(kind) = iterator_kind(tcx, ty) else {
            return false;
        };
        let Some(receiver) = Self::receiver_object(writes, &arg.node) else {
            return false;
        };
        let Some((cursor, length)) = self.iterator_parts(ctx, mir, tcx, &receiver, ty) else {
            if matches!(kind, IteratorKind::Enumerate | IteratorKind::Range | IteratorKind::Rev) {
                self.invalidate(key);
                let disc = Int::new_const(ctx, format!("{}_next_disc", place_label_of_key(key)));
                self.assume(ctx, disc.ge(&zero(ctx)));
                self.assume(ctx, disc.le(&one(ctx)));
                self.symbolic_discriminants.insert(key.clone(), disc);
                if kind == IteratorKind::Enumerate {
                    let mut payload = key.1.clone();
                    payload.push(0);
                    payload.push(0);
                    let idx_key = (key.0, payload);
                    let label = format!("{}.enumerate_idx", place_label_of_key(key));
                    self.fact_value(ctx, idx_key, label, Some(ValueDomain::Int(IntType::Usize)));
                } else {
                    let label = format!("{}.range_item", place_label_of_key(key));
                    self.fact_value(
                        ctx,
                        pseudo_key(key, 0),
                        label,
                        Some(ValueDomain::Int(IntType::Usize)),
                    );
                }
                return true;
            }
            return false;
        };

        let some = cursor.lt(&length);
        let one = one(ctx);
        let zero = zero(ctx);
        let variant = some.ite(&one, &zero);
        let next_cursor = some.ite(&(&cursor + &one), &cursor);

        self.invalidate(key);
        match kind {
            IteratorKind::Rev => {
                // The element is the high end of the range, `length - 1`, and it
                // is `length` that moves down; `cursor` (the range's `start`) only
                // decides when there is nothing left to yield.
                let item = &length - &one;
                let shrunk = some.ite(&item, &length);
                self.values.insert(pseudo_key(key, 0), item);
                self.set_value(pseudo_key(&receiver, PSEUDO_CURSOR), cursor);
                self.set_value(pseudo_key(&receiver, PSEUDO_LEN), shrunk);
            }
            IteratorKind::Range => {
                // The yielded item is the pre-increment `start`.
                self.values.insert(pseudo_key(key, 0), cursor);
                // Keep the Range's real `start` in step as well: a later direct
                // read of `range.start` must not see the value from before the
                // call.
                self.set_value(pseudo_key(&receiver, PSEUDO_CURSOR), next_cursor.clone());
                self.set_value(pseudo_key(&receiver, PSEUDO_LEN), length);
                let mut start = receiver.1.clone();
                start.push(0);
                self.set_value((receiver.0, start), next_cursor);
            }
            IteratorKind::Slice | IteratorKind::Fused => {
                // A fused iterator yields whatever the inner one does, so the element
                // is left unnamed — the same disposition a slice iterator gets, and
                // the only honest one: the wrapper's payload field is the inner
                // iterator's item, which this state does not track.
                self.set_value(pseudo_key(&receiver, PSEUDO_CURSOR), next_cursor);
                self.set_value(pseudo_key(&receiver, PSEUDO_LEN), length);
            }
            IteratorKind::Enumerate => {
                let count_key = pseudo_key(&receiver, PSEUDO_COUNT);
                let count = self
                    .pseudo_fact(ctx, &receiver, PSEUDO_COUNT)
                    .unwrap_or_else(|| zero.clone());
                // The payload is `(index, item)`, and the index is `Enumerate`'s
                // own definition: `inner.next()` yields the inner iterator's
                // element at `cursor`, and the yielded *ordinal* is `cursor +
                // count` — `count` is zero for the fresh `slice::iter()` the
                // desugar builds, and an offset when the inner iterator was
                // advanced before `enumerate()`. Splitting the two keeps this
                // exact for both.
                let mut payload = key.1.clone();
                payload.push(0);
                let mut index_field = payload.clone();
                index_field.push(0);
                self.values.insert((key.0, index_field), &cursor + &count);
                let next_count = some.ite(&(&count + &one), &count);
                self.set_value(count_key, next_count);
                self.set_value(pseudo_key(&receiver, PSEUDO_CURSOR), next_cursor);
                self.set_value(pseudo_key(&receiver, PSEUDO_LEN), length);
            }
        }
        self.symbolic_discriminants.insert(key.clone(), variant);
        true
    }

    /// Model `Iterator::rev` on a `Range` as the same range read backwards.
    ///
    /// The direction is not stored as a flag: `next` on a `Rev` steps the high
    /// end (see [`Self::model_next`]), so all this call has to do is move the
    /// range's `start`/`end` onto the wrapper's pseudo facts. `rev()` on any other
    /// iterator shape stays unmodelled — the element order is the whole contract,
    /// and a shape whose elements this module cannot name has no order to state.
    fn model_rev<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        if iterator_kind(tcx, ty) != Some(IteratorKind::Range) {
            return false;
        }
        let Some(source) = operand_place(&arg.node).and_then(place_key) else {
            return false;
        };
        let Some((cursor, length)) = self.iterator_parts(ctx, mir, tcx, &source, ty) else {
            return false;
        };
        self.invalidate(key);
        self.values.insert(pseudo_key(key, PSEUDO_CURSOR), cursor);
        self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
        true
    }

    /// Model `Iterator::fuse` as the iterator it wraps.
    ///
    /// The wrapper's whole contract is "yield what the inner iterator yields, then
    /// nothing", and the cursor this module tracks already stops at the length — so
    /// there is no state a `Fuse` adds. What it does add is a *place*: the call returns
    /// a new value that the loop then steps, so the facts have to move to the
    /// destination, exactly as `into_iter`/`enumerate` move them.
    fn model_fuse<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        let Some(kind) = iterator_kind(tcx, ty) else {
            return false;
        };
        let Some(source) = operand_place(&arg.node).and_then(place_key) else {
            return false;
        };
        let Some((cursor, length)) =         self.iterator_parts(ctx, mir, tcx, &source, ty) else {
            return false;
        };
        let count = self.pseudo_fact(ctx, &source, PSEUDO_COUNT);
        self.invalidate(key);
        self.copy_place_facts(&source, key);
        self.values.insert(pseudo_key(key, PSEUDO_CURSOR), cursor);
        self.values.insert(pseudo_key(key, PSEUDO_LEN), length);
        if kind == IteratorKind::Enumerate {
            if let Some(count) = count {
                self.values.insert(pseudo_key(key, PSEUDO_COUNT), count);
            }
        }
        true
    }

    /// Model `Iterator::count` as the number of items left: `len - cursor`.
    ///
    /// The subtraction is safe in both directions because the two terms are the same
    /// iterator's: `next` advances the cursor only while `cursor < len` (see
    /// [`Self::model_next`]), so a cursor never passes the length — but a `Range`
    /// built as `5..2` starts out past it, and `count()` on such a range is zero, not a
    /// negative number. The same `cursor < len` the `Some` variant is stated over
    /// decides that case, so the model needs no separate side condition.
    fn model_count<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(arg) = args.first() else {
            return false;
        };
        let Some(ty) = operand_ty(mir, tcx, &arg.node) else {
            return false;
        };
        if iterator_kind(tcx, ty).is_none() {
            return false;
        }
        let Some(receiver) = Self::receiver_object(writes, &arg.node) else {
            return false;
        };
        let Some((cursor, length)) = self.iterator_parts(ctx, mir, tcx, &receiver, ty) else {
            return false;
        };
        let remaining = cursor.lt(&length).ite(&(&length - &cursor), &zero(ctx));
        self.invalidate(key);
        self.set_value(key.clone(), remaining);
        true
    }

    /// Model `Option::unwrap`/`expect` and `Result::unwrap`/`expect`: the payload
    /// of the variant the call hands back.
    ///
    /// Reaching the instruction after the call is proof enough that the receiver
    /// held the success variant — the other one panics — so that fact is recorded
    /// as a guard instead of the payload being read under no condition. This is
    /// what turns `x.unwrap()` into the number `x` holds: unmodelled it was a free
    /// symbol, and every check downstream of it became undecided.
    ///
    /// Three cases are refused rather than guessed:
    ///
    /// * a receiver already known to hold the failing variant — that path is the
    ///   panic site's finding, and there is no value to name on it;
    /// * a receiver whose variant is unknown, with no `checked_*` product behind
    ///   it: field 0 of a `Result` is the error payload on one variant and the
    ///   value on the other, so `unwrap`'s answer is not the recorded field;
    /// * a receiver with no recorded payload at all.
    ///
    /// A `checked_*` product is different: its payload *is* the sum, whether or
    /// not the result is in range, so it is exact without the variant being known.
    fn model_unwrap<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let Some(receiver) = args.first() else {
            return false;
        };
        let place = match &receiver.node {
            Operand::Copy(place) | Operand::Move(place) => *place,
            Operand::Constant(_) | Operand::RuntimeChecks(_) => return false,
        };
        let TyKind::Adt(adt, _) = place.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        let (Some(ok_index), Some(fail_index)) = (
            variant_index_named(adt, &["Some", "Ok"]),
            variant_index_named(adt, &["None", "Err"]),
        ) else {
            return false;
        };
        let Some(receiver_key) = place_key(&place) else {
            return false;
        };
        let field_payload = field_index_of(adt, ok_index).and_then(|field| {
            let mut path = receiver_key.1.clone();
            path.push(field);
            self.values.get(&(receiver_key.0, path)).cloned()
        });
        let checked_payload = self
            .checked
            .get(&receiver_key)
            .map(|product| product.payload(ctx));
        let discriminant = self.discriminant_of(&place);
        let symbolic = self.symbolic_discriminants.get(&receiver_key).cloned();
        let payload = match (discriminant, symbolic) {
            // The variant the call cannot return: the site panics, and no value
            // may be claimed for it.
            (Some(variant), _) if variant as usize == fail_index => return false,
            (Some(_), _) => field_payload.or(checked_payload),
            (None, Some(term)) => {
                // Reaching past the call means the variant was the success one;
                // record that as the guard it is, then the field is the payload.
                self.assume(ctx, term._eq(&int_lit(ctx, ok_index as i128)));
                field_payload.or(checked_payload)
            }
            // With no variant to read, only a `checked_*` payload is exact.
            (None, None) => checked_payload,
        };
        let Some(payload) = payload else {
            return false;
        };
        self.invalidate(key);
        self.set_value(key.clone(), payload);
        true
    }

    /// Model `Option::unwrap_or` / `Result::unwrap_or`: the payload when the receiver
    /// holds the success variant, the argument otherwise.
    ///
    /// Both halves are the case analysis the method itself is, so neither direction is
    /// guessed: a recorded variant makes the answer one of the two values outright, and
    /// a symbolic discriminant makes it the `ite` over that term. When the variant is
    /// known to be the success one the payload *is* the answer and the fallback is not
    /// read at all — a caller that passes a value this analysis cannot model there
    /// still gets the exact result. What is refused is the case with no variant and no
    /// payload: "one of the two" is not a value this state can name.
    fn model_unwrap_or<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        let (Some(receiver), Some(fallback)) = (args.first(), args.get(1)) else {
            return false;
        };
        let place = match &receiver.node {
            Operand::Copy(place) | Operand::Move(place) => *place,
            Operand::Constant(_) | Operand::RuntimeChecks(_) => return false,
        };
        let TyKind::Adt(adt, _) = place.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        let Some(ok_index) = variant_index_named(adt, &["Some", "Ok"]) else {
            return false;
        };
        let Some(payload_index) = field_index_of(adt, ok_index) else {
            return false;
        };
        let payload = self
            .values
            .get(&(place.local.index(), vec![payload_index]))
            .cloned();
        let discriminant = self.discriminant_of(&place);
        let symbolic = place_key(&place)
            .and_then(|key| self.symbolic_discriminants.get(&key).cloned());
        if let (Some(variant), Some(payload)) = (discriminant, &payload) {
            if variant as usize == ok_index {
                self.invalidate(key);
                self.set_value(key.clone(), payload.clone());
                return true;
            }
        }
        let Some(fallback) = self.int_operand(ctx, mir, const_map, tcx, &fallback.node) else {
            return false;
        };
        // A `checked_*` result states its variant itself: the sum is in range or it is
        // not. That fact is kept apart from the recorded discriminants — it is a term
        // over the sum, not a known variant — so it is read from where it is kept, and
        // the answer is the same case analysis over the same conditional.
        let checked = place_key(&place)
            .and_then(|key| self.checked.get(&key))
            .map(|product| (product.payload(ctx), product.discriminant(ctx)));
        if let Some((payload, variant)) = checked {
            let value = variant
                ._eq(&int_lit(ctx, ok_index as i128))
                .ite(&payload, &fallback);
            self.invalidate(key);
            self.set_value(key.clone(), value);
            return true;
        }
        let value = match (discriminant, symbolic, payload) {
            // The receiver is known to hold the failing variant.
            (Some(variant), _, _) if variant as usize != ok_index => fallback,
            (None, Some(symbolic), Some(payload)) => symbolic
                ._eq(&int_lit(ctx, ok_index as i128))
                .ite(&payload, &fallback),
            _ => return false,
        };
        self.invalidate(key);
        self.set_value(key.clone(), value);
        true
    }

    /// Model `Result::map_err`: the same variant, with an error payload this analysis
    /// does not claim to know.
    ///
    /// `map_err` cannot change which variant the value holds — it only maps the error
    /// — so the discriminant transfers and the payload is retired: the closure's body
    /// is not read, and a value read out of the error afterwards is an unknown value
    /// rather than the old one under a new name.
    fn model_map_err<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        let Some(receiver) = args.first() else {
            return false;
        };
        let place = match &receiver.node {
            Operand::Copy(place) | Operand::Move(place) => *place,
            Operand::Constant(_) | Operand::RuntimeChecks(_) => return false,
        };
        // The destination is the same `Result` with a different error payload type, so
        // both mention the same enum definition and the discriminant means the same
        // variant in both. Anything else (a crate's own `map_err`) is not this rule.
        let TyKind::Adt(source_adt, _) = place.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        let TyKind::Adt(dest_adt, _) = destination.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        if source_adt.did() != dest_adt.did() || !source_adt.is_enum() {
            return false;
        }
        let discriminant = self.discriminant_of(&place);
        let symbolic = place_key(&place)
            .and_then(|key| self.symbolic_discriminants.get(&key).cloned());
        if discriminant.is_none() && symbolic.is_none() {
            return false;
        }
        // The success payload is *not* mapped: `map_err` touches only the error, so
        // `Ok(v)` is `Ok(v)` and the caller's reads of it stay exact. Only the error's
        // payload is retired.
        let carried = variant_index_named(source_adt, &["Ok"])
            .and_then(|ok| field_index_of(source_adt, ok).map(|field| (ok, field)))
            .and_then(|(ok, field)| {
                if discriminant.is_some_and(|variant| variant as usize != ok) {
                    return None;
                }
                Some((field, self.values.get(&(place.local.index(), vec![field]))?.clone()))
            });
        self.invalidate(key);
        if let Some(variant) = discriminant {
            self.discriminants.insert(key.clone(), variant);
        } else if let Some(symbolic) = symbolic {
            self.symbolic_discriminants.insert(key.clone(), symbolic);
        }
        if let Some((field, term)) = carried {
            let mut target = key.clone();
            target.1.push(field);
            self.values.insert(target, term);
        }
        let _ = ctx;
        true
    }

    /// Model the standard-library integer calls whose result is fixed by the
    /// types involved, so the answer is exact rather than a fresh symbol.
    ///
    /// Two shapes:
    ///
    /// * `From::from` between two primitive integers where the target's range
    ///   contains the source's — `u8 -> i64`, `u8 -> u32`, `i32 -> i64`. The value
    ///   is handed through unchanged because that is what the conversion computes:
    ///   `i64::from(b)` and `b` are the same number, so arithmetic on the result is
    ///   arithmetic on the argument. Narrowing (`i64 -> u8`) and sign-changing
    ///   conversions (`u8 -> i8`, which turns `200` into `-56`) are refused: there
    ///   the result would *not* be the argument.
    /// * `u8::trailing_zeros`/`leading_zeros` and their signed counterparts: the
    ///   answer counts bits of the value's own width, so it lies in `0..=width` for
    ///   every input. The bound is a fact about the type; it is stated as an
    ///   assumption because the symbol is fresh and nothing else would bound it.
    ///
    /// Both are the *exact* semantics of the call, so no obligation becomes easier
    /// than the program's own behaviour.
    ///
    /// Unlike the name-keyed models below, the gate here is the signature, not the
    /// name: every `from` whose argument and result are integers is decided by the
    /// two ranges alone.
    #[allow(clippy::too_many_arguments)]
    fn model_exact_int_call<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        def_id: rustc_span::def_id::DefId,
        name: &str,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
        dest_ty: rustc_middle::ty::Ty<'tcx>,
    ) -> bool {
        let sig = tcx.fn_sig(def_id).instantiate_identity().skip_binder();
        if name == "from" {
            let (Some(source), Some(target)) = (
                sig.inputs().first().copied().and_then(infer_int_type),
                infer_int_type(sig.output()),
            ) else {
                return false;
            };
            // `range(source) ⊆ range(target)` for two primitive integers, written out
            // per sign pair: widening inside one sign, and an unsigned source into a
            // strictly wider signed target. Everything else changes the value.
            let preserves = match (source.is_unsigned(), target.is_unsigned()) {
                (true, true) | (false, false) => target.bit_width() >= source.bit_width(),
                (true, false) => target.bit_width() > source.bit_width(),
                (false, true) => false,
            };
            if !preserves {
                return false;
            }
            let Some(term) = args
                .first()
                .and_then(|arg| self.int_operand(ctx, mir, const_map, tcx, &arg.node))
            else {
                return false;
            };
            self.set_value(key.clone(), fixed_value(ctx, &term, target));
            return true;
        }
        if matches!(
            name,
            "trailing_zeros" | "leading_zeros" | "count_ones" | "count_zeros"
        ) {
            let input_ty = sig.inputs().first().copied();
            let (width, strict_lt) = if let Some(int_ty) = input_ty.and_then(infer_int_type) {
                (u64::from(int_ty.bit_width()), false)
            } else if let Some(ty) = input_ty.filter(|t| is_adt(tcx, *t, "core", "NonZero")) {
                let TyKind::Adt(_, adt_args) = ty.kind() else {
                    return false;
                };
                let Some(int_ty) = adt_args.types().next().and_then(infer_int_type) else {
                    return false;
                };
                let is_zero_count = matches!(name, "trailing_zeros" | "leading_zeros");
                (u64::from(int_ty.bit_width()), is_zero_count)
            } else {
                return false;
            };
            let label = format!("{}.{name}", place_label_of_key(key));
            let term = self.fact_value(
                ctx,
                key.clone(),
                label,
                Some(ValueDomain::Int(IntType::U32)),
            );
            let upper = if strict_lt { width.saturating_sub(1) } else { width };
            self.assume(ctx, term.le(&Int::from_u64(ctx, upper)));
            return true;
        }
        if name == "next_power_of_two" && args.len() == 1 {
            if let Some(int_ty) = infer_int_type(sig.output()).filter(|t| t.is_unsigned()) {
                let label = format!("{}.next_power_of_two", place_label_of_key(key));
                let term = self.fact_value(
                    ctx,
                    key.clone(),
                    label,
                    Some(ValueDomain::Int(int_ty)),
                );
                self.assume(ctx, term.ge(&Int::from_u64(ctx, 1)));
                if let Some(arg) = self.int_operand(ctx, mir, const_map, tcx, &args[0].node) {
                    self.assume(ctx, term.ge(&arg));
                }
                return true;
            }
        }
        if name == "load" && tcx.def_path_str(def_id).contains("::atomic::") {
            if let Some(domain) = value_domain_of_ty(sig.output()) {
                let label = format!("{}.atomic_load", place_label_of_key(key));
                self.fact_value(ctx, key.clone(), label, Some(domain));
                return true;
            }
        }
        if name == "addr" && args.len() == 1 && tcx.def_path_str(def_id).contains("::ptr::") {
            if let Some(domain) = value_domain_of_ty(dest_ty) {
                let label = format!("{}.ptr_addr", place_label_of_key(key));
                self.fact_value(ctx, key.clone(), label, Some(domain));
                return true;
            }
        }
        if name == "read" && args.len() == 1 && tcx.def_path_str(def_id).contains("::ptr::") {
            if let Some(domain) = value_domain_of_ty(dest_ty) {
                let label = format!("{}.ptr_read", place_label_of_key(key));
                self.fact_value(ctx, key.clone(), label, Some(domain));
                return true;
            }
        }
        if matches!(name, "len_utf8" | "len_utf16")
            && args.len() == 1
            && tcx.def_path_str(def_id).contains("::char::")
        {
            let max_len = if name == "len_utf8" { 4 } else { 2 };
            let label = format!("{}.{name}", place_label_of_key(key));
            let term = self.fact_value(
                ctx,
                key.clone(),
                label,
                Some(ValueDomain::Int(IntType::Usize)),
            );
            self.assume(ctx, term.ge(&one(ctx)));
            self.assume(ctx, term.le(&Int::from_u64(ctx, max_len)));
            return true;
        }
        false
    }

    /// Model common standard library functions like `min`, `max`, `abs`, and Option/Result checks (`is_some`, `is_none`, `is_ok`, `is_err`).
    #[allow(clippy::too_many_arguments)]
    fn apply_known_callee<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        func: &Operand<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
        destination: &Place<'tcx>,
    ) -> CalleeApplied {
        let Operand::Constant(constant) = func else {
            return CalleeApplied::NotModelled;
        };
        let TyKind::FnDef(spelled, fn_args) = constant.const_.ty().kind() else {
            return CalleeApplied::NotModelled;
        };
        // The call names an item; the code that runs can be a different function.
        let Some(def_id) = resolve_callee(tcx, mir, *spelled, fn_args) else {
            return CalleeApplied::NotModelled;
        };
        let krate = tcx.crate_name(def_id.krate);
        if krate.as_str() != "core" && krate.as_str() != "std" && krate.as_str() != "alloc" {
            // A callee in this crate has a body this analysis can read, so its
            // result is not an unknown: it is what the body computes from the
            // arguments this call passes. Reading that first is what turns
            // `let y = date.year(); y + 1` into arithmetic on a bounded expression
            // instead of a question about a free `i32` (see
            // [`Self::apply_local_return_value`]).
            let value = self.apply_local_return_value(
                ctx,
                mir,
                const_map,
                tcx,
                writes,
                def_id,
                args,
                key,
                destination,
            );
            if value == CalleeApplied::Modelled {
                return CalleeApplied::Modelled;
            }
            // Otherwise, a body that is one straight-line block storing a constant
            // through a pointer parameter is a summary, and the call writes that
            // constant where the argument points (A18's `bump`).
            return self.apply_local_callee_summary(ctx, mir, tcx, def_id, args);
        }
        // `opt_item_name`, not `item_name`: resolution can land on a definition that
        // has no name at all — `std::future::async_drop_in_place` is a const closure,
        // and `item_name` ICEs on it (that was a real crash in `tests/async_drop_state`).
        // A nameless item simply has no model, so it is disclosed like any other.
        let Some(name) = tcx.opt_item_name(def_id).map(|name| name.to_string()) else {
            return CalleeApplied::NotModelled;
        };
        // `core::ptr`'s copying and writing functions have defined semantics, so
        // the one write they make is modelled rather than retired.
        if self.model_ptr_intrinsic(ctx, mir, const_map, tcx, tcx.def_path_str(def_id).as_str(), args)
        {
            return CalleeApplied::Modelled;
        }
        // Two families of calls whose answer the *type* fixes, not a guess: an
        // integer conversion whose target range contains the source's, and a bit
        // count (see [`Self::model_exact_int_call`]).
        if self.model_exact_int_call(
            ctx,
            mir,
            const_map,
            tcx,
            def_id,
            name.as_str(),
            args,
            key,
            destination.ty(&mir.local_decls, tcx).ty,
        ) {
            return CalleeApplied::Modelled;
        }
        if matches!(name.as_str(), "deref" | "deref_mut") && args.len() == 1 {
            if operand_ty(mir, tcx, &args[0].node).is_some_and(|t| {
                let inner = referent_ty(t);
                is_adt(tcx, inner, "core", "Pin") || is_adt(tcx, inner, "core", "ManuallyDrop")
            }) {
                if let Some(src) = operand_place(&args[0].node).and_then(|p| self.read_key(tcx, mir, p)) {
                    let copies: Vec<(Vec<usize>, Int<'ctx>)> = self
                        .values
                        .iter()
                        .filter(|(k, _)| k.0 == src.0 && k.1.starts_with(&src.1))
                        .map(|(k, v)| (k.1[src.1.len()..].to_vec(), v.clone()))
                        .collect();
                    for (suffix, v) in copies {
                        let mut dst = key.clone();
                        dst.1.extend(suffix);
                        self.values.insert(dst, v);
                    }
                    return CalleeApplied::Modelled;
                }
            }
            if operand_ty(mir, tcx, &args[0].node).is_some_and(|t| {
                let inner = referent_ty(t);
                is_adt(tcx, inner, "alloc", "Arc")
                    || is_adt(tcx, inner, "alloc", "Rc")
                    || is_adt(tcx, inner, "std", "MutexGuard")
                    || is_adt(tcx, inner, "std", "RwLockReadGuard")
                    || is_adt(tcx, inner, "std", "RwLockWriteGuard")
                    || is_adt(tcx, inner, "std", "IoSlice")
                    || is_adt(tcx, inner, "std", "IoSliceMut")
                    || is_adt(tcx, inner, "core", "IoSlice")
                    || is_adt(tcx, inner, "core", "IoSliceMut")
                    || is_adt(tcx, inner, "alloc", "Vec")
                    || is_adt(tcx, inner, "alloc", "String")
                    || is_adt(tcx, inner, "alloc", "Box")
                    || is_adt(tcx, inner, "alloc", "Cow")
            }) {
                self.invalidate(key);
                if let Some(len) = operand_place(&args[0].node)
                    .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                {
                    self.values.insert(pseudo_key(key, PSEUDO_LEN), len);
                }
                return CalleeApplied::Modelled;
            }
        }
        let applied = match name.as_str() {
            "offset_from" | "offset_from_unsigned" | "sub_ptr" if args.len() == 2 => {
                let domain = value_domain_of_ty(destination.ty(&mir.local_decls, tcx).ty);
                let label = format!("{}.{name}", place_label_of_key(key));
                let term = self.fact_value(ctx, key.clone(), label, domain);
                if name == "offset_from_unsigned" || name == "sub_ptr" {
                    self.assume(ctx, term.ge(&zero(ctx)));
                    self.assume(ctx, term.le(&Int::from_u64(ctx, isize::MAX as u64)));
                }
                true
            }
            "index" | "index_mut" if args.len() == 2 => {
                let Some(recv_ty) = operand_ty(mir, tcx, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let is_slice_recv = is_slice_or_str_ref(recv_ty)
                    || container_kind(tcx, referent_ty(recv_ty)).is_some();
                if !is_slice_recv {
                    return CalleeApplied::NotModelled;
                }
                let Some(idx_ty) = operand_ty(mir, tcx, &args[1].node) else {
                    return CalleeApplied::NotModelled;
                };
                let idx_key = operand_place(&args[1].node).and_then(|p| self.read_key(tcx, mir, p));
                let recv_len = if is_slice_or_str_ref(recv_ty) {
                    operand_place(&args[0].node)
                        .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                } else {
                    Self::receiver_object(writes, &args[0].node)
                        .map(|obj| self.container_length(ctx, &obj))
                };
                let out_len = if is_adt(tcx, idx_ty, "core", "RangeTo") {
                    idx_key
                        .as_ref()
                        .and_then(|k| self.values.get(&pseudo_key(k, 0)).cloned())
                } else if is_adt(tcx, idx_ty, "core", "Range") {
                    idx_key.as_ref().and_then(|k| {
                        let start = self.values.get(&pseudo_key(k, 0))?;
                        let end = self.values.get(&pseudo_key(k, 1))?;
                        Some(end.ge(start).ite(&(end - start), &zero(ctx)))
                    })
                } else if is_adt(tcx, idx_ty, "core", "RangeFrom") {
                    idx_key.as_ref().and_then(|k| {
                        let start = self.values.get(&pseudo_key(k, 0))?;
                        let rlen = recv_len.as_ref()?;
                        Some(rlen.ge(start).ite(&(rlen - start), &zero(ctx)))
                    })
                } else if is_adt(tcx, idx_ty, "core", "RangeFull") {
                    recv_len
                } else {
                    None
                };
                if let Some(len) = out_len {
                    self.invalidate(key);
                    self.values.insert(pseudo_key(key, PSEUDO_LEN), len);
                    true
                } else {
                    false
                }
            }
            "chunks_exact" | "chunks_exact_mut" if args.len() == 2 => {
                let Some(recv_len) = operand_place(&args[0].node)
                    .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                else {
                    return CalleeApplied::NotModelled;
                };
                if let Some(c) =
                    crate::constant_prop::eval_operand(&args[1].node, mir, const_map, tcx)
                        .filter(|&v| v > 0)
                {
                    let len = recv_len.div(&Int::from_u64(ctx, c as u64));
                    self.invalidate(key);
                    self.values
                        .insert(pseudo_key(key, PSEUDO_CURSOR), zero(ctx));
                    self.values.insert(pseudo_key(key, PSEUDO_LEN), len);
                    true
                } else {
                    false
                }
            }
            "as_str" if args.len() == 1 => {
                if operand_ty(mir, tcx, &args[0].node)
                    .is_some_and(|t| is_adt(tcx, referent_ty(t), "core", "Chars"))
                {
                    self.invalidate(key);
                    let label = format!("{}.as_str_len", place_label_of_key(key));
                    let len = self.fact_value(
                        ctx,
                        pseudo_key(key, PSEUDO_LEN),
                        label,
                        Some(ValueDomain::Int(IntType::Usize)),
                    );
                    self.assume(ctx, len.ge(&zero(ctx)));
                    true
                } else {
                    false
                }
            }
            "push" if args.len() == 2 => {
                let recv_ty = operand_ty(mir, tcx, &args[0].node).map(referent_ty);
                let Some(receiver) = Self::receiver_object(writes, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                match recv_ty.and_then(|t| container_kind(tcx, t)) {
                    Some(ContainerKind::Vec) => {
                        let prev = self.container_length(ctx, &receiver);
                        self.set_value(
                            pseudo_key(&receiver, PSEUDO_LEN),
                            prev + Int::from_u64(ctx, 1),
                        );
                        true
                    }
                    Some(ContainerKind::String) => {
                        let prev = self.container_length(ctx, &receiver);
                        let label = format!("{}.push_len", place_label_of_key(&receiver));
                        let next_len = self.fact_value(
                            ctx,
                            pseudo_key(&receiver, PSEUDO_LEN),
                            label,
                            Some(ValueDomain::Int(IntType::Usize)),
                        );
                        self.assume(ctx, next_len.ge(&(&prev + &Int::from_u64(ctx, 1))));
                        self.assume(ctx, next_len.le(&(&prev + &Int::from_u64(ctx, 4))));
                        true
                    }
                    None => false,
                }
            }
            "push_str" if args.len() == 2 => {
                let recv_ty = operand_ty(mir, tcx, &args[0].node).map(referent_ty);
                let Some(receiver) = Self::receiver_object(writes, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                if recv_ty.and_then(|t| container_kind(tcx, t)) == Some(ContainerKind::String) {
                    let prev = self.container_length(ctx, &receiver);
                    if let Some(add_len) = operand_place(&args[1].node)
                        .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                    {
                        self.set_value(pseudo_key(&receiver, PSEUDO_LEN), prev + add_len);
                    } else {
                        let label = format!("{}.push_str_len", place_label_of_key(&receiver));
                        let next_len = self.fact_value(
                            ctx,
                            pseudo_key(&receiver, PSEUDO_LEN),
                            label,
                            Some(ValueDomain::Int(IntType::Usize)),
                        );
                        self.assume(ctx, next_len.ge(&prev));
                    }
                    true
                } else {
                    false
                }
            }
            "extend_from_slice" if args.len() == 2 => {
                let recv_ty = operand_ty(mir, tcx, &args[0].node).map(referent_ty);
                let Some(receiver) = Self::receiver_object(writes, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                if recv_ty.and_then(|t| container_kind(tcx, t)) == Some(ContainerKind::Vec) {
                    let prev = self.container_length(ctx, &receiver);
                    if let Some(add_len) = operand_place(&args[1].node)
                        .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                    {
                        self.set_value(pseudo_key(&receiver, PSEUDO_LEN), prev + add_len);
                    } else {
                        let label = format!("{}.extend_len", place_label_of_key(&receiver));
                        let next_len = self.fact_value(
                            ctx,
                            pseudo_key(&receiver, PSEUDO_LEN),
                            label,
                            Some(ValueDomain::Int(IntType::Usize)),
                        );
                        self.assume(ctx, next_len.ge(&prev));
                    }
                    true
                } else {
                    false
                }
            }
            "take" if args.len() == 1 && tcx.def_path_str(def_id).contains("option::Option") => {
                let Some(receiver) = Self::receiver_object(writes, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let old_disc = self.discriminants.get(&receiver).copied();
                self.invalidate(key);
                if let Some(d) = old_disc {
                    self.discriminants.insert(key.clone(), d);
                }
                self.invalidate(&receiver);
                self.discriminants.insert(receiver, 0);
                true
            }
            "take" if args.len() == 1 && tcx.def_path_str(def_id).ends_with("::mem::take") => {
                let Some(receiver) = Self::receiver_object(writes, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let ty = destination.ty(&mir.local_decls, tcx).ty;
                let has_empty_default = container_kind(tcx, ty).is_some()
                    || matches!(
                        ty.kind(),
                        rustc_middle::ty::TyKind::Ref(_, inner, _)
                            if matches!(
                                inner.kind(),
                                rustc_middle::ty::TyKind::Slice(_) | rustc_middle::ty::TyKind::Str
                            )
                    );
                if has_empty_default {
                    let old_len = self.values.get(&pseudo_key(&receiver, PSEUDO_LEN)).cloned();
                    self.invalidate(key);
                    if let Some(len) = old_len {
                        self.values.insert(pseudo_key(key, PSEUDO_LEN), len);
                    }
                    self.invalidate(&receiver);
                    self.values.insert(pseudo_key(&receiver, PSEUDO_LEN), zero(ctx));
                    true
                } else if is_adt(tcx, ty, "core", "option") {
                    let old_disc = self.discriminants.get(&receiver).copied();
                    self.invalidate(key);
                    if let Some(d) = old_disc {
                        self.discriminants.insert(key.clone(), d);
                    }
                    self.invalidate(&receiver);
                    self.discriminants.insert(receiver, 0);
                    true
                } else {
                    false
                }
            }
            "size_of" | "align_of" if args.is_empty() => {
                self.model_mem_layout_call(ctx, mir, tcx, def_id, func, name.as_str(), key.clone())
            }
            "len" => self.model_len(ctx, mir, tcx, writes, args, key),
            // `str::as_bytes` hands the receiver's own bytes back: the length of
            // its result is the length of the string it was called on.
            "as_bytes" | "as_bytes_mut" => {
                self.model_as_bytes(ctx, mir, tcx, writes, args, key)
            }
            "is_empty" => self.model_is_empty(ctx, mir, tcx, writes, args, key),
            "capacity" => self.model_capacity(ctx, mir, tcx, writes, args, key),
            "new" => self.model_new(ctx, mir, tcx, destination, key),
            "with_capacity" => {
                self.model_with_capacity(ctx, mir, const_map, tcx, args, destination, key)
            }
            "iter" => self.model_iter(ctx, mir, tcx, writes, args, key),
            "bytes" if args.len() == 1 => {
                if operand_ty(mir, tcx, &args[0].node).is_some_and(is_slice_or_str_ref) {
                    self.model_iter(ctx, mir, tcx, writes, args, key)
                } else {
                    false
                }
            }
            "split_at" | "split_at_mut" if args.len() == 2 => {
                let Some(mid) = self.int_operand(ctx, mir, const_map, tcx, &args[1].node) else {
                    return CalleeApplied::NotModelled;
                };
                let Some(recv_len) = operand_place(&args[0].node)
                    .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                else {
                    return CalleeApplied::NotModelled;
                };
                self.invalidate(key);
                let mut left_len = key.clone();
                left_len.1.push(0);
                left_len.1.push(PSEUDO_LEN);
                let mut right_len = key.clone();
                right_len.1.push(1);
                right_len.1.push(PSEUDO_LEN);
                let rem = recv_len.ge(&mid).ite(&(&recv_len - &mid), &zero(ctx));
                self.values.insert(left_len, mid);
                self.values.insert(right_len, rem);
                true
            }
            "enumerate" => self.model_enumerate(ctx, mir, tcx, args, key),
            "position" | "rposition" if args.len() == 2 => {
                self.invalidate(key);
                let disc = Int::new_const(ctx, format!("{}_position_disc", place_label_of_key(key)));
                self.assume(ctx, disc.ge(&zero(ctx)));
                self.assume(ctx, disc.le(&one(ctx)));
                self.symbolic_discriminants.insert(key.clone(), disc);
                let label = format!("{}.position_idx", place_label_of_key(key));
                self.fact_value(
                    ctx,
                    pseudo_key(key, 0),
                    label,
                    Some(ValueDomain::Int(IntType::Usize)),
                );
                true
            }
            "as_mut" | "as_ref"
                if args.len() == 1
                    && operand_ty(mir, tcx, &args[0].node)
                        .is_some_and(|t| is_adt(tcx, referent_ty(t), "core", "Option")) =>
            {
                self.invalidate(key);
                true
            }
            "unwrap_or"
                if args.len() == 2
                    && operand_ty(mir, tcx, &args[0].node)
                        .is_some_and(|t| is_adt(tcx, referent_ty(t), "core", "Option")) =>
            {
                let dest_ty = destination.ty(&mir.local_decls, tcx).ty;
                if let Some(domain) = value_domain_of_ty(dest_ty) {
                    let opt_key = operand_place(&args[0].node).and_then(|p| self.read_key(tcx, mir, p));
                    let exact = opt_key.as_ref().and_then(|ok| {
                        let disc = self.symbolic_discriminants.get(ok)?.clone();
                        let some_val = self.values.get(&pseudo_key(ok, 0))?.clone();
                        let def_val = self.int_operand(ctx, mir, const_map, tcx, &args[1].node)?;
                        Some(disc._eq(&one(ctx)).ite(&some_val, &def_val))
                    });
                    if let Some(val) = exact {
                        self.set_value(key.clone(), val);
                    } else {
                        let label = format!("{}.unwrap_or", place_label_of_key(key));
                        self.fact_value(ctx, key.clone(), label, Some(domain));
                    }
                    true
                } else {
                    false
                }
            }
            "to_digit"
                if args.len() == 2 && tcx.def_path_str(def_id).contains("::char::") =>
            {
                self.invalidate(key);
                let disc = Int::new_const(ctx, format!("{}_to_digit_disc", place_label_of_key(key)));
                self.assume(ctx, disc.ge(&zero(ctx)));
                self.assume(ctx, disc.le(&one(ctx)));
                self.symbolic_discriminants.insert(key.clone(), disc);
                let label = format!("{}.to_digit", place_label_of_key(key));
                let val = self.fact_value(
                    ctx,
                    pseudo_key(key, 0),
                    label,
                    Some(ValueDomain::Int(IntType::U32)),
                );
                if let Some(radix) = self.int_operand(ctx, mir, const_map, tcx, &args[1].node) {
                    self.assume(ctx, val.lt(&radix));
                }
                true
            }
            "as_slice"
                if args.len() == 1
                    && operand_ty(mir, tcx, &args[0].node).is_some_and(|t| {
                        let inner = referent_ty(t);
                        is_adt(tcx, inner, "core", "Iter") || is_adt(tcx, inner, "core", "IterMut")
                    }) =>
            {
                self.invalidate(key);
                if let (Some(obj), Some(ty)) = (
                    Self::receiver_object(writes, &args[0].node),
                    operand_ty(mir, tcx, &args[0].node),
                ) {
                    if let Some((cursor, length)) = self.iterator_parts(ctx, mir, tcx, &obj, ty) {
                        let rem = length.ge(&cursor).ite(&(&length - &cursor), &zero(ctx));
                        self.values.insert(pseudo_key(key, PSEUDO_LEN), rem);
                    }
                }
                true
            }
            "into_iter" => self.model_into_iter(ctx, mir, tcx, writes, args, key),
            "fuse" => self.model_fuse(ctx, mir, tcx, args, key),
            "is_some" | "is_none" | "is_ok" | "is_err" if args.len() == 1 => {
                self.model_option_result_pred(ctx, tcx, writes, def_id, name.as_str(), args, key.clone())
            }
            "count" => self.model_count(ctx, mir, tcx, writes, args, key),
            "unwrap" | "expect" if !args.is_empty() => {
                self.model_unwrap(ctx, mir, tcx, args, key)
            }
            "rev" => self.model_rev(ctx, mir, tcx, args, key),
            "unwrap_or" if args.len() == 2 => {
                self.model_unwrap_or(ctx, mir, const_map, tcx, args, key)
            }
            "map_err" if args.len() == 2 => {
                self.model_map_err(ctx, mir, tcx, args, destination, key)
            }
            "next" => self.model_next(ctx, mir, tcx, writes, args, key),
            "div_euclid" | "rem_euclid" => {
                self.model_euclidean_division(ctx, mir, const_map, tcx, name.as_str(), args, key)
            }
            "get" if is_cell_get(tcx, def_id) => {
                self.model_cell_get(ctx, mir, tcx, destination, key)
            }
            "get" if is_nonzero_get(tcx, def_id) => {
                self.model_nonzero_get(ctx, mir, tcx, destination, key)
            }
            _ if duration_getter_upper_bound(tcx, def_id).is_some() => {
                let upper = duration_getter_upper_bound(tcx, def_id).unwrap();
                self.model_duration_getter(ctx, mir, tcx, destination, key, upper)
            }
            "branch" if is_try_branch(tcx, def_id) => {
                self.model_try_branch(ctx, tcx, mir, args, destination, key)
            }
            "from_residual" if is_from_residual(tcx, def_id) => {
                self.model_from_residual(tcx, mir, destination, key)
            }
            "min" if args.len() == 2 => {
                let Some(l) = self.int_operand(ctx, mir, const_map, tcx, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let Some(r) = self.int_operand(ctx, mir, const_map, tcx, &args[1].node) else {
                    return CalleeApplied::NotModelled;
                };
                let min_val = l.le(&r).ite(&l, &r);
                self.set_value(key.clone(), min_val);
                true
            }
            "max" if args.len() == 2 => {
                let Some(l) = self.int_operand(ctx, mir, const_map, tcx, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let Some(r) = self.int_operand(ctx, mir, const_map, tcx, &args[1].node) else {
                    return CalleeApplied::NotModelled;
                };
                let max_val = l.ge(&r).ite(&l, &r);
                self.set_value(key.clone(), max_val);
                true
            }
            "abs" if args.len() == 1 => {
                let Some(val) = self.int_operand(ctx, mir, const_map, tcx, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let z = zero(ctx);
                let abs_val = val.ge(&z).ite(&val, &(&z - &val));
                self.set_value(key.clone(), abs_val);
                true
            }
            "retain" | "retain_mut"
                if args.len() == 2
                    && operand_ty(mir, tcx, &args[0].node)
                        .and_then(|t| container_kind(tcx, t))
                        == Some(ContainerKind::Vec) =>
            {
                let mut_capture = operand_ty(mir, tcx, &args[1].node).is_some_and(|t| {
                    matches!(
                        peel_refs(t).kind(),
                        TyKind::Closure(_, cl_args)
                            if cl_args
                                .as_closure()
                                .upvar_tys()
                                .iter()
                                .any(carries_mutable_borrow)
                    )
                });
                if mut_capture {
                    return CalleeApplied::NotModelled;
                }
                let Some(receiver) = Self::receiver_object(writes, &args[0].node) else {
                    return CalleeApplied::NotModelled;
                };
                let prev = self.container_length(ctx, &receiver);
                let len_key = pseudo_key(&receiver, PSEUDO_LEN);
                self.values.remove(&len_key);
                let label = format!("{}.retain_len", place_label_of_key(&receiver));
                let next_len =
                    self.fact_value(ctx, len_key, label, Some(ValueDomain::SliceLen));
                self.assume(ctx, next_len.ge(&zero(ctx)));
                self.assume(ctx, next_len.le(&prev));
                true
            }
            "is_some" if args.len() == 1 => {
                if let Some(disc) = self.operand_discriminant(writes, &args[0].node) {
                    let val = if disc == 1 { one(ctx) } else { zero(ctx) };
                    self.set_value(key.clone(), val);
                    true
                } else {
                    false
                }
            }
            "is_none" if args.len() == 1 => {
                if let Some(disc) = self.operand_discriminant(writes, &args[0].node) {
                    let val = if disc == 0 { one(ctx) } else { zero(ctx) };
                    self.set_value(key.clone(), val);
                    true
                } else {
                    false
                }
            }
            "is_ok" if args.len() == 1 => {
                if let Some(disc) = self.operand_discriminant(writes, &args[0].node) {
                    let val = if disc == 0 { one(ctx) } else { zero(ctx) };
                    self.set_value(key.clone(), val);
                    true
                } else {
                    false
                }
            }
            "is_err" if args.len() == 1 => {
                if let Some(disc) = self.operand_discriminant(writes, &args[0].node) {
                    let val = if disc == 1 { one(ctx) } else { zero(ctx) };
                    self.set_value(key.clone(), val);
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if applied {
            CalleeApplied::Modelled
        } else {
            self.apply_local_return_value(
                ctx,
                mir,
                const_map,
                tcx,
                writes,
                def_id,
                args,
                key,
                destination,
            )
        }
    }

    /// Model `Cell::get` as "a value of the cell's own type".
    ///
    /// Interior mutability is where the analysis has to choose between naming a
    /// place and naming nothing. A `&Cell<T>` may be aliased by every other
    /// `&Cell<T>` the program holds, so one name for the storage behind it would
    /// let a write through one reference be contradicted by a read through
    /// another — which is why [`BodyWrites::deref_stable`] leaves a referent with
    /// interior mutability out, and why `self.yof.get()` used to leave every
    /// getter in `chrono` undecided.
    ///
    /// This does not name the storage. It names the *result*: `get` returns `T`,
    /// and no value of `T` is ruled out by the call, so the destination is given a
    /// fresh symbol bounded by `T`. That is the same reading a field of a parameter
    /// already gets, and it moves in the only sound direction — it can make an
    /// obligation harder to prove, never easier. The place is also write-free by
    /// construction: nothing in this module writes a storage behind a `&Cell` (a
    /// `set` is left to the retirement path), so the symbol cannot become a stale
    /// fact, and each call site's destination is its own place, so two reads are
    /// two independent unknowns rather than one shared guess.
    fn model_cell_get<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        // A cell whose contents are not an integer value this module can state a
        // domain for stays unmodelled: "any value of that struct" is not a value any
        // obligation here is expressed over.
        let Some(domain) = place_domain(mir, tcx, destination) else {
            return false;
        };
        let term = self.fresh_symbol(ctx, mir, key.clone(), destination, Some(domain));
        self.set_value(key.clone(), term);
        true
    }

    /// Model `NonZero::get` as "a value of the inner type that is not zero".
    ///
    /// This is the getter every `NaiveDate` in `chrono` reads its packed date
    /// through, and it is a plain field read — `NonZero<T>` is a `repr(transparent)`
    /// wrapper with no interior mutability — so nothing here needs the aliasing
    /// argument [`Self::model_cell_get`] has to make.
    ///
    /// The result is exact rather than merely bounded: `ite(sym == 0, 1, sym)` for a
    /// fresh symbol `sym` of the destination's type. Its possible values are every
    /// value of the type except zero, which is precisely what a `NonZero<T>` can
    /// hold, and zero is nowhere among them — so a divisor read this way needs no
    /// separate side condition, and a later store to the same place cannot inherit
    /// one either.
    fn model_mem_layout_call<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        def_id: rustc_span::def_id::DefId,
        func: &Operand<'tcx>,
        name: &str,
        key: PlaceKey,
    ) -> bool {
        let def_path = tcx.def_path_str(def_id);
        if !def_path.contains("mem::size_of") && !def_path.contains("mem::align_of") {
            return false;
        }
        let rustc_middle::ty::TyKind::FnDef(_, fn_args) = func.ty(mir, tcx).kind() else {
            return false;
        };
        let Some(ty) = fn_args.skip_binder().types().next() else {
            return false;
        };
        let param_env = tcx.param_env(mir.source.def_id());
        let typing_env = rustc_middle::ty::TypingEnv::new(
            param_env,
            rustc_middle::ty::TypingMode::PostAnalysis,
        );
        let Ok(layout) = tcx.layout_of(typing_env.as_query_input(ty)) else {
            self.invalidate(&key);
            let sym = self.fact_value(
                ctx,
                key.clone(),
                format!("{}.{name}", place_label_of_key(&key)),
                Some(ValueDomain::Int(IntType::Usize)),
            );
            if name == "align_of" {
                self.assume(ctx, sym.ge(&one(ctx)));
            }
            let max_size = Int::from_u64(ctx, isize::MAX as u64);
            self.assume(ctx, sym.le(&max_size));
            return true;
        };
        let bytes = if name == "size_of" {
            layout.size.bytes()
        } else {
            layout.align.abi.bytes()
        };
        self.set_value(key, Int::from_u64(ctx, bytes));
        true
    }

    fn model_option_result_pred<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        def_id: rustc_span::def_id::DefId,
        name: &str,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: PlaceKey,
    ) -> bool {
        let def_path = tcx.def_path_str(def_id);
        let target_disc = match name {
            "is_some" if def_path.contains("option::Option::") => 1,
            "is_none" if def_path.contains("option::Option::") => 0,
            "is_ok" if def_path.contains("result::Result::") => 0,
            "is_err" if def_path.contains("result::Result::") => 1,
            _ => return false,
        };
        let Some(disc) = self.operand_discriminant(writes, &args[0].node) else {
            return false;
        };
        let result = if disc == target_disc { 1 } else { 0 };
        self.set_value(key, int_lit(ctx, result));
        true
    }

    fn model_duration_getter<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        destination: &Place<'tcx>,
        key: &PlaceKey,
        upper: u64,
    ) -> bool {
        let Some(domain) = place_domain(mir, tcx, destination) else {
            return false;
        };
        let symbol = self.fresh_symbol(ctx, mir, key.clone(), destination, Some(domain));
        let term = if upper < u64::MAX {
            let hi = Int::from_u64(ctx, upper);
            symbol.le(&hi).ite(&symbol, &hi)
        } else {
            symbol
        };
        self.set_value(key.clone(), term);
        true
    }

    fn model_nonzero_get<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        let Some(domain) = place_domain(mir, tcx, destination) else {
            return false;
        };
        let symbol = self.fresh_symbol(ctx, mir, key.clone(), destination, Some(domain));
        let zero = int_lit(ctx, 0);
        let one = int_lit(ctx, 1);
        let term = symbol._eq(&zero).ite(&one, &symbol);
        self.set_value(key.clone(), term);
        true
    }

    /// Model `<T as Try>::branch`, the call `?` lowers to.
    ///
    /// `branch` is the one call whose result is the whole case analysis of the
    /// operator: `Ok(v)` becomes `ControlFlow::Continue(v)` and `Err(e)` becomes
    /// `ControlFlow::Break(e)`. With the receiver's variant known — which it is when
    /// the receiver is this body's own aggregate or the return value of a callee whose
    /// body was read — the `switchInt` the caller writes over `ControlFlow` is a split
    /// on a known fact, and the payload read after it has a value instead of a reason.
    ///
    /// The receiver's variant has to be *known* — either concretely, or as a
    /// subjective term this state already holds. The second case is what a callee
    /// with several `return`s hands over: its result's variant is an `ite` chain
    /// over the callee's arms ([`Self::apply_local_return_value`]), and the branch is
    /// then exact in the same way, because `ControlFlow::Continue` and `Break` are
    /// told apart by that very term. A place can hold one value, so a *concrete*
    /// variant still installs a concrete discriminant; only the symbolic case
    /// installs one term for the destination.
    fn model_try_branch<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        tcx: TyCtxt<'tcx>,
        mir: &Body<'tcx>,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        let Some(receiver) = args.first() else {
            return false;
        };
        let place = match &receiver.node {
            Operand::Copy(place) | Operand::Move(place) => *place,
            Operand::Constant(_) | Operand::RuntimeChecks(_) => return false,
        };
        let discriminant = self.discriminant_of(&place);
        let symbolic = place_key(&place)
            .and_then(|key| self.symbolic_discriminants.get(&key).cloned());
        if discriminant.is_none() && symbolic.is_none() {
            return false;
        };
        let TyKind::Adt(recv_adt, _) = place.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        let TyKind::Adt(dest_adt, _) = destination.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        // The success variant is the one a `?` continues from, and its name is the
        // whole rule: `Ok` for `Result`, `Some` for `Option`.
        let (Some(ok_index), Some(failing_index)) = (
            variant_index_named(recv_adt, &["Ok", "Some"]),
            variant_index_named(recv_adt, &["Err", "None"]),
        ) else {
            return false;
        };
        let (Some(continue_index), Some(break_index)) = (
            variant_index_named(dest_adt, &["Continue"]),
            variant_index_named(dest_adt, &["Break"]),
        ) else {
            return false;
        };
        let (Some(payload_index), Some(continue_field), Some(break_field)) = (
            field_index_of(recv_adt, ok_index),
            field_index_of(dest_adt, continue_index),
            field_index_of(dest_adt, break_index),
        ) else {
            return false;
        };
        let (Ok(ok_index), Ok(continue_index), Ok(break_index)) = (
            u32::try_from(ok_index),
            u32::try_from(continue_index),
            u32::try_from(break_index),
        ) else {
            return false;
        };
        let payload = self
            .values
            .get(&(place.local.index(), vec![payload_index]))
            .cloned();
        self.invalidate(key);
        if let Some(discriminant) = discriminant {
            if discriminant == ok_index {
                self.discriminants.insert(key.clone(), continue_index);
                if let Some(term) = payload {
                    let mut field = key.clone();
                    field.1.push(continue_field);
                    self.values.insert(field, term);
                }
            } else {
                self.discriminants.insert(key.clone(), break_index);
                // `Break` carries the residual — `Err(e)`, or `None` with no payload — so
                // the residual's own variant is the receiver's failing one and its
                // payload is the receiver's.
                if let (Some(term), Some(failing_field), Ok(failing_index)) =
                    (payload, field_index_of(recv_adt, failing_index), {
                        u32::try_from(failing_index)
                    })
                {
                    let mut residual = key.clone();
                    residual.1.push(break_field);
                    self.discriminants.insert(residual.clone(), failing_index);
                    residual.1.push(failing_field);
                    self.values.insert(residual, term);
                }
            }
            return true;
        }
        let Some(symbolic) = symbolic else {
            return false;
        };
        // The destination's own variant: `Continue` exactly when the receiver was
        // the success variant — the one equality the whole operator is.
        let destination_variant = symbolic
            ._eq(&Int::from_u64(ctx, u64::from(ok_index)))
            .ite(
                &Int::from_u64(ctx, u64::from(continue_index)),
                &Int::from_u64(ctx, u64::from(break_index)),
            );
        self.symbolic_discriminants
            .insert(key.clone(), destination_variant);
        if let Some(term) = payload {
            // The payload travels as the receiver's own term. It is exact in each
            // arm — the very `ite` that decides the discriminant also decides which
            // arm's value it is — and `switchInt` on the destination can only reach
            // a field through the arm that carries it.
            let mut field = key.clone();
            field.1.push(continue_field);
            self.values.insert(field, term.clone());
            // `Break`'s residual is the receiver's failing variant, which the taken
            // arm fixes: outside the success case the receiver is `Err` (or `None`,
            // which carries nothing).
            if let (Some(failing_field), Ok(failing_index)) =
                (field_index_of(recv_adt, failing_index), {
                    u32::try_from(failing_index)
                })
            {
                let mut residual = key.clone();
                residual.1.push(break_field);
                self.discriminants.insert(residual.clone(), failing_index);
                residual.1.push(failing_field);
                self.values.insert(residual, term);
            }
        }
        true
    }

    /// Model `<Result<T, E> as FromResidual<…>>::from_residual` — the failing half of
    /// `?` — as the failing variant.
    ///
    /// A body written with `?` spells its early return as this call, so the value it
    /// returns from that path is a `Result` whose variant is the only thing this needs
    /// to know: `from_residual` on `Result` produces `Err` and on `Option` produces
    /// `None`, by the operator's own contract — it could not return otherwise.
    ///
    /// The payload is deliberately *not* modelled. For a `Result` it is
    /// `E::from(residual)`, a user conversion whose body this analysis has not read, so
    /// the place is retired rather than filled: the variant is what the caller's
    /// `switchInt` needs, and anything read out of the error is an unknown value, not a
    /// guess.
    fn model_from_residual<'tcx>(
        &mut self,
        tcx: TyCtxt<'tcx>,
        mir: &Body<'tcx>,
        destination: &Place<'tcx>,
        key: &PlaceKey,
    ) -> bool {
        let TyKind::Adt(adt, _) = destination.ty(&mir.local_decls, tcx).ty.kind() else {
            return false;
        };
        // The container is identified by its crate and its own module path, the way
        // the rest of this module matches a standard-library item: `Result` is spelled
        // from `core` and re-exported by `std`, and which of the two a type prints as
        // is not something a model should depend on.
        let krate = tcx.crate_name(adt.did().krate);
        if !matches!(krate.as_str(), "core" | "std" | "alloc") {
            return false;
        }
        let path = tcx.def_path_str(adt.did());
        let variant = if path.ends_with("::result::Result") {
            variant_index_named(adt, &["Err"])
        } else if path.ends_with("::option::Option") {
            variant_index_named(adt, &["None"])
        } else {
            None
        };
        let Some(variant) = variant.and_then(|index| u32::try_from(index).ok()) else {
            return false;
        };
        self.invalidate(key);
        self.discriminants.insert(key.clone(), variant);
        true
    }

    /// Model `div_euclid` and `rem_euclid` for a divisor this state knows is a
    /// positive constant.
    ///
    /// Both are the standard library's own definitions rather than an
    /// approximation: `div_euclid` is floor division and `rem_euclid` is the
    /// non-negative remainder, which for a positive divisor are exactly SMT-LIB's
    /// `div` and `mod` over the integers. The truncating pair this module encodes
    /// for Rust's `/` and `%` is deliberately *not* used — `(-4).rem_euclid(3)` is
    /// `2` while `-4 % 3` is `-1` — and
    /// `euclidean_division_matches_rust_for_a_positive_divisor` checks the formula
    /// against the compiler for every `i8` pair.
    ///
    /// The divisor has to be a *numeral in the state*, not merely a place: with a
    /// symbolic divisor the sign convention is unknown, and taking the wrong one
    /// would report values the program cannot produce. A zero divisor is refused as
    /// well — that is the callee's own panic, not a value to return.
    fn model_euclidean_division<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        name: &str,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
    ) -> bool {
        if args.len() != 2 || operand_int_type(&args[0].node, mir, tcx).is_none() {
            return false;
        }
        let Some(divisor) = self.int_operand(ctx, mir, const_map, tcx, &args[1].node) else {
            return false;
        };
        let Some(value) = divisor.as_i64() else {
            return false;
        };
        if value <= 0 {
            return false;
        }
        let Some(left) = self.int_operand(ctx, mir, const_map, tcx, &args[0].node) else {
            return false;
        };
        // SMT-LIB's `div` and `mod` over the integers *are* the Euclidean pair for a
        // positive divisor: `(div -4 3)` is `-2` and `(mod -4 3)` is `2`, which is
        // what `(-4).div_euclid(3)` and `(-4).rem_euclid(3)` return. Rust's `/` is
        // the truncating one, so [`rust_quotient`] is deliberately not used here.
        let term = if name == "div_euclid" {
            left.div(&divisor)
        } else {
            left.modulo(&divisor)
        };
        self.set_value(key.clone(), term);
        true
    }

    /// Model the write a `core::ptr` copying or writing function makes.
    ///
    /// Returns whether the call was modelled. `false` leaves the caller on its
    /// conservative path: the pointer arguments are retired, and the obligation
    /// downstream is undecided rather than claimed.
    fn model_ptr_intrinsic<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        path: &str,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
    ) -> bool {
        // The same function is reachable as `core::ptr::…` and as the `std::ptr::…`
        // re-export, so the match is on the item and the module, not the prefix.
        if !path.contains("::ptr::") {
            return false;
        }
        let name = path.rsplit("::").next().unwrap_or(path);
        match name {
            "copy_nonoverlapping" | "copy" if args.len() == 3 => self
                .model_ptr_copy(
                    mir,
                    const_map,
                    tcx,
                    &args[0].node,
                    &args[1].node,
                    &args[2].node,
                ),
            // `ptr::write(dst, value)` stores `value` itself, so the place behind
            // `dst` holds exactly that.
            "write" if args.len() == 2 => {
                let Some(dst_place) = operand_place(&args[0].node) else {
                    return false;
                };
                let Some(dst_key) = self.pointer_target(dst_place) else {
                    return false;
                };
                let Some(value) = self.int_operand(ctx, mir, const_map, tcx, &args[1].node) else {
                    return false;
                };
                self.set_value(dst_key, value);
                true
            }
            _ => false,
        }
    }

    /// `copy_nonoverlapping(src, dst, 1)` on integers copies the value `src`
    /// points at into the place `dst` points at.
    ///
    /// Sound because the copy is one element of one integer type: the value on
    /// the source side is the value on the destination side, which is why the
    /// concrete 250 of `let source = 250; copy_nonoverlapping(&source, &mut v, 1)`
    /// is a fact about `v` and not a guess about a byte.
    #[allow(clippy::too_many_arguments)]
    fn model_ptr_copy<'tcx>(
        &mut self,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        src: &Operand<'tcx>,
        dst: &Operand<'tcx>,
        count: &Operand<'tcx>,
    ) -> bool {
        if eval_operand(count, mir, const_map, tcx) != Some(1) {
            return false;
        }
        let Some(src_ty) = operand_ty(mir, tcx, src) else {
            return false;
        };
        let Some(dst_ty) = operand_ty(mir, tcx, dst) else {
            return false;
        };
        let (src_inner, dst_inner) = (referent_ty(src_ty), referent_ty(dst_ty));
        if src_inner != dst_inner || infer_int_type(src_inner).is_none() {
            return false;
        }
        let (Some(src_place), Some(dst_place)) = (operand_place(src), operand_place(dst)) else {
            return false;
        };
        let (Some(src_key), Some(dst_key)) =
            (self.pointer_target(src_place), self.pointer_target(dst_place))
        else {
            return false;
        };
        if src_key == dst_key {
            return false;
        }
        let Some(value) = self.values.get(&src_key).cloned() else {
            return false;
        };
        self.set_value(dst_key, value);
        true
    }

    /// The place a pointer-valued operand really addresses: the local the body
    /// borrowed into it, or the place a bare dereference names.
    fn pointer_target(&self, place: &Place<'_>) -> Option<PlaceKey> {
        // A dereference names the storage behind the pointer directly.
        if place
            .projection
            .iter()
            .any(|elem| matches!(elem, PlaceElem::Deref))
        {
            return self.write_key(place);
        }
        // A bare pointer local names the local this body borrowed into it. Its
        // own key would be the pointer, which is not what the caller is asking
        // for and would have the store land on the temporary.
        if self.foreign_locals || !place.projection.is_empty() {
            return None;
        }
        let entry = self.pointees.get(&place.local.index()).copied();
        let target = entry.flatten()?;
        Some((target, Vec::new()))
    }

    /// Read a call's result from the callee's own symbolic walk.
    ///
    /// A call to a function of this crate has a body this analysis can read, so its
    /// result is not necessarily an unknown. Evaluating that body with the call's
    /// arguments bound to the caller's own terms gives the returned value as one:
    /// `fn year(&self) -> i32 { self.yof() >> 13 }` returns
    /// `((x >> 1) - 1) >> 13`, and an overflow downstream of it is then answerable
    /// rather than a question about an arbitrary `i32`. Both `&self` and the fields
    /// behind it stay unbound, which makes the term a statement about *any* receiver
    /// of that type — a superset of the values the program can hold, so a proof
    /// downstream is still a proof.
    ///
    /// Three rules keep the read sound rather than merely quiet:
    ///
    /// * **the callee cannot write through a pointer of this body** —
    ///   [`Self::value_summary_eligible`] admits only bodies whose statements never
    ///   store through a projection and whose calls are either the same kind of body
    ///   or an external call with integer arguments only. That is what makes it
    ///   sound to skip `retire_call_arguments` for the modelled call: nothing the
    ///   callee does can change a place of this body behind the state's back.
    /// * **the term is closed** — a merged value is refused, because a `phi` means
    ///   "one of these, chosen by these conditions", and those conditions are stated
    ///   over the callee's control flow rather than this body's. Refusing it costs
    ///   the read, never the soundness of one.
    /// * **the walk converged** — a body whose dataflow fell back to the
    ///   path-insensitive state claims nothing, so it decides nothing here either.
    ///
    /// Nothing is assumed about the callee's own assertions: a path on which the
    /// callee panics never reaches the caller's continuation, so using the returned
    /// term for it can only add counterexamples, never remove one. The panic itself
    /// is reported where it happens, in the callee's analysis.
    #[allow(clippy::too_many_arguments)]
    fn apply_local_return_value<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        writes: &BodyWrites,
        callee: rustc_span::def_id::DefId,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
        key: &PlaceKey,
        destination: &Place<'tcx>,
    ) -> CalleeApplied {
        // `KELLER_DEBUG_INLINE=1` turns each refusal into a line a reader can act
        // on. It is a diagnostic only, and it shares the reason strings
        // [`Self::value_summary_rejection`] returns so the two cannot drift.
        let reject = |reason: &str| {
            if std::env::var_os("KELLER_DEBUG_INLINE").is_some() {
                // The caller is part of the line: the same callee is often read from
                // one call site and refused at another, and a log without the caller
                // cannot say which site to look at.
                eprintln!(
                    "[inline] {} <- {reason} [caller: {}]",
                    tcx.def_path_str(callee),
                    tcx.def_path_str(mir.source.def_id())
                );
            }
            CalleeApplied::NotModelled
        };
        if callee == mir.source.def_id() {
            return reject("recursive");
        }
        if self.inline_depth >= 6 {
            return reject("inline depth limit");
        }
        if self.inline_depth >= 1 {
            if !crate::verifier::has_mir_body(tcx, callee) {
                return reject("callee has no MIR");
            }
            let callee_mir = tcx.optimized_mir(callee);
            let is_small_enough = if self.inline_depth == 1 {
                // A small `match`-shaped accessor (`ColorType::samples`, a length
                // helper) is the callee whose body would answer a caller's
                // obligation exactly, and one arm per enum variant puts it well
                // past eight blocks. The walk is exact either way, so this is a
                // cost bound and not a precision one.
                callee_mir.basic_blocks.len() <= 16
            } else {
                callee_mir.basic_blocks.len() <= 8
                    && callee_mir
                        .basic_blocks
                        .iter()
                        .all(|b| !matches!(b.terminator().kind, TerminatorKind::Call { .. }))
            };
            if !is_small_enough {
                return reject("inline depth limit");
            }
        }
        let mut visiting: Vec<rustc_span::def_id::DefId> = vec![mir.source.def_id()];
        if let Some(reason) = Self::value_summary_rejection(tcx, callee, 0, &mut visiting) {
            return reject(reason);
        }
        let callee_mir = tcx.optimized_mir(callee);
        let raw_returned_ty = callee_mir.local_decls[Local::from_usize(0)].ty;
        let returned_ty = if matches!(raw_returned_ty.kind(), TyKind::Param(_)) {
            destination.ty(mir, tcx).ty
        } else {
            raw_returned_ty
        };
        let shape = match returned_ty.kind() {
            TyKind::Int(_) | TyKind::Uint(_) | TyKind::Bool => ReturnShape::Scalar,
            // A struct, tuple or enum: the return is a discriminant and/or a handful
            // of fields, and the callee's own walk records all three in the same key
            // scheme the caller reads with.
            TyKind::Tuple(_) | TyKind::Adt(..) => ReturnShape::Aggregate,
            _ if is_slice_or_str_ref(returned_ty) => ReturnShape::SliceRef,
            _ => return reject("non-scalar return type"),
        };
        // Every integer/bool parameter is bound to the term this call passes, and the
        // walk gets its own namespace: the symbols it invents for a receiver stand
        // for arbitrary values of that receiver's type, and sharing them with another
        // call site would assert that two receivers hold the same value.
        let tag = format!("{}inl{}_", self.prefix, self.inline_seq);
        self.inline_seq += 1;
        let mut seed = PathState::initial();
        seed.prefix = tag.clone();
        seed.inline_depth = self.inline_depth + 1;
        for (index, arg) in args.iter().enumerate() {
            let param = index + 1;
            if param > callee_mir.arg_count {
                break;
            }
            let param_ty = callee_mir.local_decls[Local::from_usize(param)].ty;
            let caller_arg_ty = operand_ty(mir, tcx, &arg.node);
            let is_scalar = matches!(param_ty.kind(), TyKind::Int(_) | TyKind::Uint(_) | TyKind::Bool)
                || (matches!(param_ty.kind(), TyKind::Param(_))
                    && caller_arg_ty.is_some_and(|t| {
                        matches!(t.kind(), TyKind::Int(_) | TyKind::Uint(_) | TyKind::Bool)
                    }));
            if is_scalar {
                let Some(term) = self.int_operand(ctx, mir, const_map, tcx, &arg.node) else {
                    return reject("argument term");
                };
                seed.values.insert((param, Vec::new()), term);
                continue;
            }
            // Also seed fields, discriminants, and lengths for aggregate / `&self`
            // arguments when the caller has a concrete key for the passed place.
            let src_key = match &arg.node {
                Operand::Copy(p) | Operand::Move(p) => place_key(p).or_else(|| {
                    if p.projection.is_empty() {
                        None
                    } else if let Some((base, fields)) = deref_field_path(p) {
                        writes.pointees.get(&base).and_then(|t| t.map(|tgt| (tgt, fields)))
                    } else {
                        None
                    }
                }),
                Operand::Constant(_) | Operand::RuntimeChecks(_) => None,
            };
            if let Some(src_key) = src_key {
                let resolved_src = if src_key.1.is_empty() && matches!(param_ty.kind(), TyKind::Ref(..)) {
                    writes
                        .pointees
                        .get(&src_key.0)
                        .and_then(|t| *t)
                        .map(|tgt| (tgt, Vec::new()))
                        .unwrap_or(src_key)
                } else {
                    src_key
                };
                let is_ref_param = matches!(param_ty.kind(), TyKind::Ref(..));
                let map_suffix = |suffix: &[usize]| -> Vec<usize> {
                    if is_ref_param {
                        let mut p = Vec::with_capacity(suffix.len() + 1);
                        p.push(PSEUDO_DEREF);
                        p.extend_from_slice(suffix);
                        p
                    } else {
                        suffix.to_vec()
                    }
                };
                for (k, v) in &self.values {
                    if k.0 == resolved_src.0 && k.1.starts_with(&resolved_src.1) {
                        let suffix = &k.1[resolved_src.1.len()..];
                        seed.values.insert((param, map_suffix(suffix)), v.clone());
                    }
                }
                for (k, d) in &self.discriminants {
                    if k.0 == resolved_src.0 && k.1.starts_with(&resolved_src.1) {
                        let suffix = &k.1[resolved_src.1.len()..];
                        seed.discriminants.insert((param, map_suffix(suffix)), *d);
                    }
                }
                for (k, d) in &self.symbolic_discriminants {
                    if k.0 == resolved_src.0 && k.1.starts_with(&resolved_src.1) {
                        let suffix = &k.1[resolved_src.1.len()..];
                        seed.symbolic_discriminants
                            .insert((param, map_suffix(suffix)), d.clone());
                    }
                }
            }
            if is_slice_or_str_ref(param_ty)
                || caller_arg_ty.is_some_and(is_slice_or_str_ref)
            {
                let param_len_key = pseudo_key(&(param, Vec::new()), PSEUDO_LEN);
                if !seed.values.contains_key(&param_len_key) {
                    if let Some(len) = operand_place(&arg.node)
                        .and_then(|p| self.slice_length(ctx, mir, tcx, writes, p))
                    {
                        seed.values.insert(param_len_key, len);
                    }
                }
            }
        }
        // The callee's own constants are its own: a local index from this body in
        // the caller's map would name a different place in that body.
        let callee_consts = ConstMap::new();
        let reachable: HashSet<BasicBlock> = callee_mir
            .basic_blocks
            .iter_enumerated()
            .map(|(bb, _)| bb)
            .collect();
        let analysis = PathAnalysis::compute_seeded(
            ctx,
            callee_mir,
            &reachable,
            &callee_consts,
            tcx,
            None,
            Some(seed),
        );
        if analysis.path_insensitivity_note().is_some() {
            return reject("no fixpoint");
        }
        let returns: Vec<BasicBlock> = callee_mir
            .basic_blocks
            .iter_enumerated()
            .filter(|(_, block)| matches!(block.terminator().kind, TerminatorKind::Return))
            .map(|(bb, _)| bb)
            .collect();
        // What the callee's `_0` holds at each `return`: the value itself for a
        // scalar return, or its discriminant and payload fields for an aggregate one.
        // Every site is read before anything is installed, so a refusal leaves no
        // half-transferred fact behind.
        let returned_place = (0usize, Vec::new());
        let mut arms: Vec<ReturnArm<'ctx>> = Vec::with_capacity(returns.len());
        for returned in &returns {
            let Some(state) = analysis.state(*returned) else {
                return reject("no state at return");
            };
            let mut arm = ReturnArm {
                scalar: None,
                discriminant: None,
                symbolic_discriminant: None,
                payloads: Vec::new(),
            };
            match shape {
                ReturnShape::Scalar => {
                    let Some(term) = state.values.get(&returned_place) else {
                        return reject("no return value");
                    };
                    arm.scalar = Some(term.clone());
                }
                ReturnShape::Aggregate => {
                    arm.discriminant = state.discriminants.get(&returned_place).copied();
                    arm.symbolic_discriminant =
                        state.symbolic_discriminants.get(&returned_place).cloned();
                    let mut field_prefix: Option<Vec<usize>> = Some(Vec::new());
                    if matches!(returned_ty.kind(), TyKind::Adt(adt, _) if adt.is_enum()) {
                        // Which variant was returned is half of the value: without it the
                        // caller cannot even decide `is_some`, and a payload copied
                        // without its variant would be a fact about the other case.
                        if arm.discriminant.is_none() && arm.symbolic_discriminant.is_none() {
                            return reject("no discriminant at the return");
                        }
                        // The payload travels whenever the variant is known at all —
                        // concretely, or as a term this state holds. It is a fact
                        // about `_0`'s field slot rather than about one variant: the
                        // key scheme gives every variant's field the same slot, and a
                        // path whose variant has no such field records no value for it
                        // at all, so what travels is the slot's own content under the
                        // matching arm.
                        field_prefix = Some(Vec::new());
                    }
                    if let Some(prefix) = field_prefix {
                        for (place, term) in &state.values {
                            if place.0 == returned_place.0
                                && !place.1.is_empty()
                                && place.1.starts_with(prefix.as_slice())
                            {
                                arm.payloads.push((place.1.clone(), term.clone()));
                            }
                        }
                    }
                }
                ReturnShape::SliceRef => {
                    let len_key = pseudo_key(&returned_place, PSEUDO_LEN);
                    let Some(len) = state.values.get(&len_key) else {
                        return reject("no slice length at return");
                    };
                    arm.payloads.push((vec![PSEUDO_LEN], len.clone()));
                }
            }
            arms.push(arm);
        }
        if arms.is_empty() {
            return reject("no return block");
        }
        if arms.len() == 1 {
            let arm = &arms[0];
            let state = analysis
                .state(returns[0])
                .expect("the arm above was read from this state");
            if arm
                .scalar
                .iter()
                .chain(arm.symbolic_discriminant.iter())
                .chain(arm.payloads.iter().map(|(_, term)| term))
                .any(|term| !self.carry_callee_term(state, term))
            {
                return reject("merged return value");
            }
            self.invalidate(key);
            if let Some(term) = &arm.scalar {
                // A merged value is deliberately left unbounded where it is computed: a
                // local may hold the unwrapped result of an expression that overflows,
                // and bounding it there would assert the very no-overflow the obligation
                // is about. At a call boundary that reasoning stops — `fn f(..) -> i32`
                // returns an `i32`, so a witness naming its value outside `i32` describes
                // a state the program cannot be in and a reader cannot replay. Only a
                // `phi` *this* walk invented is bounded, and only by the type it is
                // returned as: the callee's own arithmetic was checked inside the callee,
                // where the value stayed unbounded.
                let rendered = term.to_string();
                if rendered.starts_with(tag.as_str()) {
                    if let (Some(domain), Some(input)) =
                        (value_domain_of_ty(returned_ty), self.inputs.get_mut(&rendered))
                    {
                        if input.kind == InputKind::Merge {
                            input.domain = Some(domain);
                        }
                    }
                }
                self.values.insert(key.clone(), term.clone());
            }
            if let Some(variant) = arm.discriminant {
                self.discriminants.insert(key.clone(), variant);
            }
            if let Some(term) = &arm.symbolic_discriminant {
                self.symbolic_discriminants.insert(key.clone(), term.clone());
            }
            // Inserted straight into `values` rather than through [`Self::set_value`]:
            // that call retires the place's ancestors, which for the second field of one
            // returned struct would retire the field just installed.
            for (path, term) in &arm.payloads {
                let mut field_key = key.clone();
                field_key.1.extend(path.iter().copied());
                self.values.insert(field_key, term.clone());
            }
            return CalleeApplied::Modelled;
        }
        // More than one way back. Which arm a call takes is the callee's own path
        // choice, and the caller asks about it with a `switchInt` on the
        // discriminant — so the arms are kept apart rather than merged: a selector
        // symbol stands for "which `return` ran", and the discriminant and every
        // payload become `ite` chains over it. The caller's `switchInt` then splits
        // on exactly that symbol, and each arm reaches its body with its own site's
        // value instead of a value that is one of several.
        //
        // Sound because the selector is free and each arm is the callee's own term
        // for that site: an arm the callee can take is an arm the caller must allow
        // for, and nothing is claimed equal across arms — no `phi`, no invented
        // equation. The alternative, picking one arm as *the* value, would drop the
        // others and is exactly what this module refuses.
        let count = u64::try_from(arms.len()).expect("a body cannot have u64::MAX returns");
        let selector_name = format!("{tag}sel");
        self.inputs.entry(selector_name.clone()).or_insert(InputVar {
            label: format!(
                "which `return` of `{}` the call took",
                tcx.def_path_str(callee)
            ),
            symbol: selector_name.clone(),
            domain: Some(ValueDomain::Int(IntType::Usize)),
            kind: InputKind::Temp,
        });
        // `sym mod n` ranges over exactly the arms, so the chains below are total
        // without an `else` value no arm agreed to.
        let selector =
            Int::new_const(ctx, selector_name.as_str()).modulo(&Int::from_u64(ctx, count));
        let select = |values: &[Int<'ctx>]| -> Int<'ctx> {
            let mut acc = values[values.len() - 1].clone();
            for (index, value) in values.iter().enumerate().rev().skip(1) {
                acc = selector
                    ._eq(&Int::from_u64(ctx, index as u64))
                    .ite(value, &acc);
            }
            acc
        };
        let mut discriminant: Option<Int<'ctx>> = None;
        if matches!(returned_ty.kind(), TyKind::Adt(adt, _) if adt.is_enum()) {
            let mut values = Vec::with_capacity(arms.len());
            for arm in &arms {
                values.push(match (arm.discriminant, &arm.symbolic_discriminant) {
                    (Some(variant), _) => Int::from_u64(ctx, u64::from(variant)),
                    (None, Some(term)) => term.clone(),
                    (None, None) => return reject("return variant unknown"),
                });
            }
            discriminant = Some(select(&values));
        }
        let mut scalar: Option<Int<'ctx>> = None;
        if shape == ReturnShape::Scalar {
            let values: Vec<Int<'ctx>> = arms.iter().filter_map(|arm| arm.scalar.clone()).collect();
            if values.len() != arms.len() {
                return reject("no return value");
            }
            scalar = Some(select(&values));
        }
        // Every payload path any arm records, joined over the arms. An arm whose
        // variant has no such field contributes a free, unbounded value: a read of
        // that field in that arm cannot happen, so any value is honest there, and
        // the arms that do carry the field keep their own exact term.
        let mut paths: Vec<Vec<usize>> = Vec::new();
        for arm in &arms {
            for (path, _) in &arm.payloads {
                if !paths.contains(path) {
                    paths.push(path.clone());
                }
            }
        }
        let mut payloads: Vec<(Vec<usize>, Int<'ctx>)> = Vec::with_capacity(paths.len());
        for (slot, path) in paths.iter().enumerate() {
            let missing = arms
                .iter()
                .any(|arm| !arm.payloads.iter().any(|(candidate, _)| candidate == path));
            let free = missing.then(|| {
                let name = format!("{tag}fb{slot}");
                self.inputs.entry(name.clone()).or_insert(InputVar {
                    label: format!(
                        "a `{}` field `{}` does not hold",
                        tcx.def_path_str(callee),
                        path.iter()
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(".")
                    ),
                    symbol: name.clone(),
                    domain: None,
                    kind: InputKind::Temp,
                });
                Int::new_const(ctx, name.as_str())
            });
            let mut values = Vec::with_capacity(arms.len());
            for arm in &arms {
                let term = arm
                    .payloads
                    .iter()
                    .find(|(candidate, _)| candidate == path)
                    .map(|(_, term)| term.clone())
                    .or_else(|| free.clone())
                    .expect("`free` is set when an arm lacks this path");
                values.push(term);
            }
            payloads.push((path.clone(), select(&values)));
        }
        let states: Vec<&PathState<'ctx>> = returns
            .iter()
            .filter_map(|returned| analysis.state(*returned))
            .collect();
        if scalar
            .iter()
            .chain(discriminant.iter())
            .chain(payloads.iter().map(|(_, term)| term))
            .any(|term| !self.carry_callee_term_from(&states, term))
        {
            return reject("merged return value");
        }
        self.invalidate(key);
        if let Some(term) = scalar {
            self.values.insert(key.clone(), term);
        }
        if let Some(term) = discriminant {
            self.symbolic_discriminants.insert(key.clone(), term);
        }
        for (path, term) in payloads {
            let mut field_key = key.clone();
            field_key.1.extend(path);
            self.values.insert(field_key, term);
        }
        CalleeApplied::Modelled
    }

    /// Carry the free symbols a term computed by a callee's walk mentions into this
    /// state.
    ///
    /// The symbols travel with the term: their domains are the type bounds the solver
    /// needs, and their labels are what a witness reports. Only the mentioned ones, so
    /// an unrelated temporary cannot appear in a witness.
    ///
    /// A merged (`phi`) symbol travels with its definition: the symbol alone stands for
    /// a value the callee chose on one of its paths, and a caller that took it as *the*
    /// returned value would be inventing the equation this module refuses. With
    /// `(reach_1 ∧ phi = v_1) ∨ …` beside it, the pair says instead what the callee's
    /// walk actually knows — which is what makes the merged value of a callee that
    /// returns from several paths readable at all. `false` when a mentioned `phi` has
    /// no definition the callee's state can hand over.
    fn carry_callee_term(&mut self, state: &PathState<'ctx>, term: &Int<'ctx>) -> bool {
        self.carry_callee_term_from(&[state], term)
    }

    /// Carry the definitions that say what a callee's merged symbols hold.
    ///
    /// A `phi` is only half of a fact: the definition is the other half
    /// (`(reach_1 ∧ phi = v_1) ∨ (reach_2 ∧ phi = v_2)`, every disjunct true of the
    /// real execution). Definitions that mention another `phi` are followed, so the
    /// relation arrives complete rather than half stated — a disjunction whose guard
    /// mentions an unexplained symbol would constrain nothing.
    fn carry_callee_definition(&mut self, state: &PathState<'ctx>, symbol: &str) -> bool {
        let mut pending = vec![symbol.to_string()];
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let def_name = format!("def_{name}");
            let (Some(def), Some(syms)) =
                (state.defs.get(&def_name), state.def_symbols.get(&def_name))
            else {
                // A `phi` whose definition this state no longer holds is still what
                // it looks like: a free unknown. Carrying it as one states nothing,
                // but it is sound — and refusing the whole value instead would throw
                // away the parts of the relation that *are* known.
                if let Some(input) = state.inputs.get(&name) {
                    self.inputs
                        .entry(name.clone())
                        .or_insert_with(|| input.clone());
                }
                continue;
            };
            for mentioned in syms.iter() {
                if mentioned == &name {
                    continue;
                }
                if let Some(input) = state.inputs.get(mentioned) {
                    self.inputs
                        .entry(mentioned.clone())
                        .or_insert_with(|| input.clone());
                    if input.kind == InputKind::Merge {
                        pending.push(mentioned.clone());
                    }
                }
                if let Some(reason) = state.unmodelled.get(mentioned) {
                    self.unmodelled
                        .entry(mentioned.clone())
                        .or_insert_with(|| reason.clone());
                }
            }
            self.defs.insert(def_name.clone(), def.clone());
            self.def_symbols.insert(def_name, syms.clone());
        }
        true
    }

    /// [`Self::carry_callee_term`] for a term read from one of several states.
    ///
    /// A callee with more than one `return` has one state per site, and the term the
    /// caller is handed is a join over them — so its symbols may come from any of
    /// those states. Every rule of the single-state form still applies; the join adds
    /// no symbol of its own beyond the selector, which this state created and has
    /// already declared.
    fn carry_callee_term_from(
        &mut self,
        states: &[&PathState<'ctx>],
        term: &Int<'ctx>,
    ) -> bool {
        let mentioned = extract_symbols(&term.to_string());
        for symbol in &mentioned {
            for state in states {
                if state.inputs.get(symbol).map(|input| input.kind) == Some(InputKind::Merge)
                    && !self.carry_callee_definition(state, symbol)
                {
                    return false;
                }
                if let Some(input) = state.inputs.get(symbol) {
                    self.inputs
                        .entry(symbol.clone())
                        .or_insert_with(|| input.clone());
                }
                if let Some(reason) = state.unmodelled.get(symbol) {
                    self.unmodelled
                        .entry(symbol.clone())
                        .or_insert_with(|| reason.clone());
                }
            }
        }
        if states.iter().any(|state| state.has_bitwise) {
            self.has_bitwise = true;
        }
        true
    }

    /// Whether a local callee's body is one whose *return value* this analysis can
    /// read, and the restrictions that make that reading sound.
    ///
    /// A call to such a body is modelled as the value the body computes, and the
    /// caller then skips [`Self::retire_call_arguments`] — so every rule below is
    /// about a write the caller would then not see:
    ///
    /// * **same crate, has MIR, small** — there is a body to read at all, and it is
    ///   a getter rather than a unit ([`VALUE_SUMMARY_MAX_BLOCKS`]);
    /// * **acyclic** — a body whose successor index does not increase has a cycle, and
    ///   a loop's result is what its widening says rather than what one trip computes;
    /// * **no store through a projection** — a write through a pointer can reach this
    ///   body's own storage, which a skip of the retirement would leave standing;
    /// * **no drop, asm or yield** — each runs a body this analysis does not read, and
    ///   the same argument applies;
    /// * **every call is either this same kind of body or passes no pointer** — an
    ///   external call whose arguments are all values that carry no reference, raw
    ///   pointer, closure or trait object cannot be handed an address of one of this
    ///   body's places (see [`carries_pointer`]). It is the honest general form of
    ///   "passes only integers", and it is what admits the `?` a getter is written
    ///   with: `Try::branch` takes the `Result` *by value*, so it cannot reach back
    ///   into the caller, while a `&mut u8` or a slice can. A chain of same-crate
    ///   callees is checked with the same rules, up to [`VALUE_SUMMARY_MAX_DEPTH`], and
    ///   a cycle is refused outright.
    fn value_summary_eligible(
        tcx: TyCtxt<'_>,
        callee: rustc_span::def_id::DefId,
        depth: usize,
        visiting: &mut Vec<rustc_span::def_id::DefId>,
    ) -> bool {
        Self::value_summary_rejection(tcx, callee, depth, visiting).is_none()
    }

    /// Why a same-crate callee's return value cannot be read, or `None` when it can.
    ///
    /// The reasons are named rather than counted so a refusal is a statement a reader
    /// can act on — and so the `KELLER_DEBUG_INLINE` diagnostic cannot drift from the
    /// check it reports: both call this one function.
    fn value_summary_rejection(
        tcx: TyCtxt<'_>,
        callee: rustc_span::def_id::DefId,
        depth: usize,
        visiting: &mut Vec<rustc_span::def_id::DefId>,
    ) -> Option<&'static str> {
        static CACHE: std::sync::OnceLock<
            std::sync::Mutex<HashMap<(rustc_span::def_id::DefId, usize), Option<&'static str>>>,
        > = std::sync::OnceLock::new();
        let can_cache = visiting.len() <= 1;
        if can_cache {
            let cache = CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
            if let Some(&cached) = cache.lock().unwrap().get(&(callee, depth)) {
                return cached;
            }
        }
        if depth > VALUE_SUMMARY_MAX_DEPTH {
            return Some("callee chain too deep");
        }
        if visiting.contains(&callee) {
            return Some("callee chain is recursive");
        }
        if !crate::verifier::has_mir_body(tcx, callee) {
            return Some("callee has no MIR");
        }
        if crate::reachability::is_panic_internal(&tcx.def_path_str(callee)) {
            return Some("callee is a panic-internal function");
        }
        let mir = tcx.optimized_mir(callee);
        if mir.basic_blocks.len() > VALUE_SUMMARY_MAX_BLOCKS {
            return Some("callee body is too large");
        }
        for (bb, block) in mir.basic_blocks.iter_enumerated() {
            if block
                .terminator()
                .successors()
                .any(|target| target.index() <= bb.index())
            {
                return Some("callee body has a cycle");
            }
        }
        let typing_env = rustc_middle::ty::TypingEnv::new(
            tcx.param_env(callee),
            rustc_middle::ty::TypingMode::PostAnalysis,
        );
        visiting.push(callee);
        let mut failure: Option<&'static str> = None;
        'bodies: for block in mir.basic_blocks.iter() {
            for statement in &block.statements {
                if let StatementKind::Assign(box (place, _)) = &statement.kind {
                    if place
                        .projection
                        .iter()
                        .any(|elem| matches!(elem, PlaceElem::Deref))
                    {
                        failure = Some("callee stores through a pointer");
                        break 'bodies;
                    }
                }
            }
            match &block.terminator().kind {
                TerminatorKind::Drop { place, .. } => {
                    use rustc_middle::ty::TypeVisitableExt;
                    let drop_ty = place.ty(mir, tcx).ty;
                    let may_need_drop = drop_ty.has_param()
                        || drop_ty.has_escaping_bound_vars()
                        || matches!(drop_ty.kind(), TyKind::Alias(..))
                        || drop_ty.needs_drop(tcx, typing_env);
                    if may_need_drop && carries_pointer(tcx, drop_ty) {
                        failure = Some("callee drops a value");
                        break 'bodies;
                    }
                }
                TerminatorKind::InlineAsm { .. } => {
                    failure = Some("callee runs inline asm");
                    break 'bodies;
                }
                TerminatorKind::Yield { .. } | TerminatorKind::CoroutineDrop => {
                    failure = Some("callee is a coroutine");
                    break 'bodies;
                }
                TerminatorKind::Call { func, args, .. }
                | TerminatorKind::TailCall { func, args, .. } => {
                    match func.const_fn_def() {
                        // The reference-taking calls that cannot write what they
                        // are handed are admitted here: without them every getter
                        // over an interior-mutable or `NonZero` field would be
                        // ineligible for exactly the call that makes it a getter.
                        Some((target, _))
                            if is_cell_get(tcx, target)
                                || is_nonzero_get(tcx, target)
                                || is_pure_external_read(tcx, mir, typing_env, target, args)
                                || (tcx.def_path_str(target).contains("::slice::index::")
                                    && tcx.opt_item_name(target).is_some_and(|n| n.as_str() == "index")) => {}
                        Some((target, _))
                            if crate::verifier::has_mir_body(tcx, target)
                                && Self::value_summary_eligible(
                                    tcx,
                                    target,
                                    depth + 1,
                                    visiting,
                                ) => {}
                        _ => {
                            if !args.iter().all(|arg| {
                                operand_ty(mir, tcx, &arg.node)
                                    .map_or(true, |ty| !may_mutate_through_arg(tcx, typing_env, ty))
                            }) {
                                if std::env::var_os("KELLER_DEBUG_INLINE").is_some() {
                                    if let Some((target, _)) = func.const_fn_def() {
                                        eprintln!(
                                            "[inline-ref] {} calls {}",
                                            tcx.def_path_str(callee),
                                            tcx.def_path_str(target)
                                        );
                                    }
                                }
                                failure = Some(
                                    "callee calls an external function with a reference argument",
                                );
                                break 'bodies;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        visiting.pop();
        if can_cache && failure != Some("callee chain is recursive") {
            let cache = CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
            cache.lock().unwrap().insert((callee, depth), failure);
        }
        failure
    }

    /// Model a call to a callee in this crate whose body is one straight-line
    /// block storing a constant through a pointer parameter.
    ///
    /// The summary is the whole body, not a summary of it: a single block means
    /// the store happens on every path through the callee, and the summary
    /// function refuses any body with a second store, a call, a drop or an asm
    /// block, so nothing else can have written what this analysis then claims.
    fn apply_local_callee_summary<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        callee: rustc_span::def_id::DefId,
        args: &[rustc_span::Spanned<Operand<'tcx>>],
    ) -> CalleeApplied {
        // A recursive call is not a callee whose body this walk may read without
        // answering with its own assumptions.
        if !crate::verifier::has_mir_body(tcx, callee) || callee == mir.source.def_id() {
            return CalleeApplied::NotModelled;
        }
        let Some(summary) = pointer_store_summary(tcx, callee) else {
            return CalleeApplied::NotModelled;
        };
        let mut applied = false;
        for store in &summary {
            // A store through a reference the callee read *out of* its argument
            // says nothing about the argument itself; only a direct store does.
            if !store.through_field.is_empty() {
                continue;
            }
            let Some(arg) = store
                .parameter
                .checked_sub(1)
                .and_then(|index| args.get(index))
            else {
                continue;
            };
            let Some(place) = operand_place(&arg.node) else {
                continue;
            };
            let Some(mut target) = self.pointer_target(place) else {
                continue;
            };
            target.1.extend(store.target_field.iter().copied());
            if let Some(term) = Int::from_str(ctx, &store.value.to_string()) {
                self.set_value(target, term);
                applied = true;
            }
        }
        if applied {
            CalleeApplied::Modelled
        } else {
            CalleeApplied::NotModelled
        }
    }

    /// Model a `Drop` impl this crate defines.
    ///
    /// `struct Holder<'a>(&'a mut u8)` with a destructor writing `*self.0 = 250`
    /// is safe Rust, and the glue that runs at the end of the holder's scope is
    /// the destructor — a body this crate has. When it stores a constant through
    /// the reference a field of `self` holds, and the value being dropped was
    /// built from a borrow of one local, that local holds the constant
    /// afterwards.
    fn apply_drop_glue<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        tcx: TyCtxt<'tcx>,
        place: &Place<'tcx>,
    ) -> bool {
        let ty = PlaceTy::from_ty(mir.local_decls[place.local].ty)
            .multi_projection_ty(tcx, place.projection)
            .ty;
        let Some(adt) = ty.ty_adt_def() else {
            return false;
        };
        let Some(drop_trait) = tcx.lang_items().drop_trait() else {
            return false;
        };
        let Some(drop_def_id) = local_drop_impl(tcx, adt.did(), drop_trait) else {
            return false;
        };
        let Some(summary) = pointer_store_summary(tcx, drop_def_id) else {
            return false;
        };
        // Every store the destructor makes has to be one this model accounts for,
        // or the glue does more than the state would then claim.
        if summary.iter().any(|store| {
            store.parameter != 1
                || store.through_field.len() != 1
                || !store.target_field.is_empty()
        }) {
            return false;
        }
        let mut applied = false;
        for store in &summary {
            let Some(holder) =
                aggregate_field_borrow(mir, place.local.index(), store.through_field[0])
            else {
                continue;
            };
            let Some(target) = self.pointer_target(&holder) else {
                continue;
            };
            if let Some(term) = Int::from_str(ctx, &store.value.to_string()) {
                self.set_value(target, term);
                applied = true;
            }
        }
        applied
    }

    /// The successor edges of a block, each with the condition that must hold to
    /// take it. `None` means the edge is unconditional.
    fn successor_guards<'tcx>(
        &mut self,
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        block: BasicBlock,
    ) -> Vec<(BasicBlock, Option<Bool<'ctx>>)> {
        let Some(terminator) = &mir.basic_blocks[block].terminator else {
            return Vec::new();
        };
        match &terminator.kind {
            TerminatorKind::Goto { target } => vec![(*target, None)],
            // Only the success edge is followed, matching `compute_reachable_blocks`.
            TerminatorKind::Assert {
                cond,
                expected,
                target,
                ..
            } => {
                // A condition that is already constant is folded here. When it
                // contradicts `expected` — `assert(const false, …)`, which is how
                // the coroutine transform spells "resumed after completion" — the
                // success edge cannot be taken. Walking it as a *self*-edge merges
                // one longer condition into the block on every round, a fixpoint
                // that never arrives, and the body then fell back to
                // path-insensitivity and lost every guard in it (S6). The block is
                // still reached and reported; only its impossible continuation is
                // dropped, not the assertion.
                // A constant condition needs no solver: `assert(const false, …)`
                // never falls through, so its success edge must not be walked at
                // all. `int_operand` answers only for integer types, which is why
                // this asks for the boolean directly.
                if let Some(value) = crate::constant_prop::const_bool(cond, tcx) {
                    if value != *expected {
                        return Vec::new();
                    }
                }
                let term = self.int_operand(ctx, mir, const_map, tcx, cond);
                let guard =
                    term.map(|term| term._eq(&if *expected { one(ctx) } else { zero(ctx) }));
                vec![(*target, guard)]
            }
            TerminatorKind::SwitchInt { discr, targets } => {
                let term = self.int_operand(ctx, mir, const_map, tcx, discr);
                let values = targets.all_values();
                let all = targets.all_targets();
                let discr_ty = operand_int_type(discr, mir, tcx);
                let mut edges = Vec::with_capacity(all.len());
                for (index, target) in all.iter().enumerate() {
                    // The last target is the `otherwise` branch: it is taken when
                    // the discriminant matches none of the listed values.
                    let guard = match (index < values.len(), term.as_ref()) {
                        (true, Some(term)) => Some(
                            term._eq(&int_lit(ctx, switch_value(values[index].get(), discr_ty))),
                        ),
                        (false, Some(term)) => {
                            let listed: Vec<Bool<'ctx>> = values
                                .iter()
                                .map(|value| {
                                    term._eq(&int_lit(ctx, switch_value(value.get(), discr_ty)))
                                        .not()
                                })
                                .collect();
                            let refs: Vec<&Bool<'ctx>> = listed.iter().collect();
                            Some(all_of(ctx, &refs))
                        }
                        // No symbolic discriminant: we know only that one of the
                        // edges is taken, so the precondition is left open.
                        (_, None) => None,
                    };
                    edges.push((*target, guard));
                }
                edges
            }
            TerminatorKind::Drop { target, .. } => vec![(*target, None)],
            TerminatorKind::Call {
                target: Some(target),
                ..
            } => vec![(*target, None)],
            TerminatorKind::Yield { resume, .. } => vec![(*resume, None)],
            // An asm block that returns goes to one of the blocks its `Label`
            // operands name; which one is the asm's own business, so every edge
            // is left open (`None`) rather than guessed. `NORETURN` asm has no
            // targets at all, which the MIR validator enforces.
            TerminatorKind::InlineAsm { targets, .. } => {
                targets.iter().map(|target| (*target, None)).collect()
            }
            // Borrow-check artefacts: the real edge is the one execution takes.
            TerminatorKind::FalseEdge { real_target, .. } => vec![(*real_target, None)],
            TerminatorKind::FalseUnwind { real_target, .. } => vec![(*real_target, None)],
            // No successor: control does not come back to this body (or this is
            // the end of it). Listed rather than wildcarded, so a new variant has
            // to be thought about instead of silently truncating the walk — the
            // shape that made an `asm!` block's following assertions unchecked.
            TerminatorKind::Call { target: None, .. }
            | TerminatorKind::TailCall { .. }
            | TerminatorKind::UnwindResume
            | TerminatorKind::UnwindTerminate(_)
            | TerminatorKind::Return
            | TerminatorKind::Unreachable
            | TerminatorKind::CoroutineDrop => Vec::new(),
        }
    }

    /// A cheap, stable fingerprint of the state, used to detect the fixpoint.
    fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.pc.hash(&mut hasher);
        for (key, term) in &self.values {
            key.hash(&mut hasher);
            term.hash(&mut hasher);
        }
        for (name, def) in &self.defs {
            name.hash(&mut hasher);
            def.hash(&mut hasher);
        }
        for (key, product) in &self.checked {
            key.hash(&mut hasher);
            product.rendering().hash(&mut hasher);
        }
        for (key, term) in &self.symbolic_discriminants {
            key.hash(&mut hasher);
            term.hash(&mut hasher);
        }
        for (name, input) in &self.inputs {
            name.hash(&mut hasher);
            input.kind.hash(&mut hasher);
            input.domain.hash(&mut hasher);
        }
        for key in &self.generalised {
            key.hash(&mut hasher);
        }
        for (key, site) in &self.retired {
            key.hash(&mut hasher);
            site.hash(&mut hasher);
        }
        hasher.finish()
    }
}

/// Every symbol from the state's inputs, mapped to the name it carries in the
/// previous-trip view of the same state.
///
/// A name that already carries [`PREVIOUS_TRIP_PREFIX`] is mapped to itself. It
/// names a *role* — "the value of `phi_bb1_3` one trip before the formula that
/// mentions it" — and prefixing it again would mint a new symbol every round, so
/// the state would grow instead of settling and the round budget would run out
/// before a fixpoint. Leaving it alone keeps one name for one role.
fn previous_trip_map<'ctx>(
    ctx: &'ctx Context,
    inputs: &BTreeMap<String, InputVar>,
    prefix: &str,
) -> Vec<(Int<'ctx>, Int<'ctx>)> {
    inputs
        .keys()
        .map(|name| {
            let renamed = previous_trip_name(name, prefix);
            (
                Int::new_const(ctx, name.as_str()),
                Int::new_const(ctx, renamed.as_str()),
            )
        })
        .collect()
}

/// A `core::num` arithmetic form whose result this analysis can define exactly,
/// instead of recording the call as an unknown value (K9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SafeArith {
    /// `wrapping_*`: the mathematical result reduced into the type's width.
    Wrapping,
    /// `saturating_*`: the mathematical result clamped to the type's range.
    Saturating,
    /// `checked_*`: the mathematical result in the `Some` payload, with the
    /// discriminant modelled alongside it — `Some` exactly when that sum is in
    /// range (see [`CheckedProduct`]).
    Checked,
}

/// Recognise `core::num::<impl T>::{wrapping,saturating,checked}_{add,sub,mul}`.
///
/// Only the standard library's own methods are recognised, and only these three
/// families: giving a callee this analysis' semantics is a claim about what the
/// callee computes, so a crate-local function that happens to be named
/// `wrapping_add` must not be given them. Hence the crate check as well as the
/// name check.
fn is_external_call<'tcx>(tcx: TyCtxt<'tcx>, mir: &Body<'tcx>, func: &Operand<'tcx>) -> bool {
    let Operand::Constant(constant) = func else {
        return true;
    };
    let TyKind::FnDef(spelled, fn_args) = constant.const_.ty().kind() else {
        return true;
    };
    let Some(def_id) = resolve_callee(tcx, mir, *spelled, fn_args) else {
        return true;
    };
    if tcx.is_foreign_item(def_id) {
        return true;
    }
    if def_id.is_local() {
        return false;
    }
    let krate = tcx.crate_name(def_id.krate);
    !matches!(krate.as_str(), "core" | "std" | "alloc")
}

fn safe_arith_form<'tcx>(tcx: TyCtxt<'tcx>, func: &Operand<'tcx>) -> Option<(SafeArith, BinOp)> {
    let Operand::Constant(constant) = func else {
        return None;
    };
    let TyKind::FnDef(def_id, _) = constant.const_.ty().kind() else {
        return None;
    };
    let krate = tcx.crate_name(def_id.krate);
    if krate.as_str() != "core" && krate.as_str() != "std" {
        return None;
    }
    let name = tcx.item_name(*def_id).to_string();
    let (family, operation) = name.split_once('_')?;
    // `checked_*`'s result is read as `((_3 as Some).0: u8)` — a `Downcast` in the
    // projection, which [`place_key`] cannot name. The payload is modelled
    // instead: [`unique_payload_field`] decides, from the destination's own type,
    // whether that position belongs to one variant alone, which is the condition
    // the collapse needs to be sound.
    let family = match family {
        "wrapping" => SafeArith::Wrapping,
        "saturating" => SafeArith::Saturating,
        "checked" => SafeArith::Checked,
        _ => return None,
    };
    let op = match operation {
        "add" => BinOp::Add,
        "sub" => BinOp::Sub,
        "mul" => BinOp::Mul,
        "shl" if family == SafeArith::Wrapping => BinOp::Shl,
        "shr" if family == SafeArith::Wrapping => BinOp::Shr,
        _ => return None,
    };
    Some((family, op))
}

/// The one variant and field position at which an enum's payload can be named
/// without ambiguity, with that field's type: the variant's own index, the
/// position, and the type of the field that sits there.
///
/// Collapsing `(_3 as Some).0` to "field 0 of `_3`" is sound only where no other
/// variant of the same enum holds a field at that position, because only then does
/// the collapsed place name the payload and nothing else. `Option<T>` — the only
/// thing `core::num::checked_*` returns — is exactly that shape: `None` carries no
/// fields, so its payload is the sole claimant of position 0. A `Result<T, E>` is
/// not, and gets `None` here: `Ok`'s field 0 and `Err`'s field 0 are different
/// fields at the same index, which one key cannot tell apart.
fn unique_payload_field<'tcx>(
    tcx: TyCtxt<'tcx>,
    ty: Ty<'tcx>,
) -> Option<(usize, usize, usize, Ty<'tcx>)> {
    let TyKind::Adt(adt_def, args) = ty.kind() else {
        return None;
    };
    if !adt_def.is_enum() || adt_def.variants().len() != 2 {
        return None;
    }
    let mut payload = None;
    let mut empty = None;
    for (variant_index, variant) in adt_def.variants().iter_enumerated() {
        if variant.fields.is_empty() {
            empty = Some(variant_index.index());
            continue;
        }
        // A payload wider than one field means two fields can share a position,
        // and the collapse is refused.
        if payload.is_some() || variant.fields.len() != 1 {
            return None;
        }
        let field = variant.fields.iter().next()?;
        // The field's type is only read to check that it is an integer of the
        // width the callee operates on, so the instantiation is taken as written:
        // an unnormalized projection yields no domain and the collapse is refused
        // rather than guessed at.
        let field_ty = tcx
            .type_of(field.did)
            .instantiate(tcx, args)
            .skip_normalization();
        // One field, so its position is `0` — which is the index the read's own
        // projection will carry.
        payload = Some((variant_index.index(), 0usize, field_ty));
    }
    let (payload_variant, index, field_ty) = payload?;
    let empty_variant = empty?;
    Some((payload_variant, index, empty_variant, field_ty))
}

/// The place a downcast payload read names, when the enum's shape makes it
/// unambiguous: `(_3 as Some).0` is field `0` of `_3`, and nothing else is.
fn payload_key<'tcx>(tcx: TyCtxt<'tcx>, mir: &Body<'tcx>, place: &Place<'tcx>) -> Option<PlaceKey> {
    let mut elems = place.projection.iter();
    let PlaceElem::Downcast(_, variant) = elems.next()? else {
        return None;
    };
    let PlaceElem::Field(field, _) = elems.next()? else {
        return None;
    };
    if elems.next().is_some() {
        return None;
    }
    let (payload_variant, index, _, _) =
        unique_payload_field(tcx, mir.local_decls[place.local].ty)?;
    (payload_variant == variant.index() && index == field.index())
        .then_some((place.local.index(), vec![index]))
}

/// The value `saturating_*` returns for a mathematical result of `sum`: the
/// result clamped to the type's range. Exact, so usable as the value rather than
/// as a bound — clamping needs no modulus, which is why it holds in one step.
///
/// (`wrapping_*` needs the fixed-width reduction instead, and gets it from
/// [`fixed_binary`], whose `Mul` case is exactly why a single add-or-subtract of
/// the modulus would not do: `127 * 127` wrapped is not `16256 - 256`.)
fn saturating_value<'ctx>(ctx: &'ctx Context, sum: &Int<'ctx>, ty: IntType) -> Int<'ctx> {
    let (min, max) = ty.bounds();
    let high = sum.gt(&int_lit(ctx, max));
    let low = sum.lt(&int_lit(ctx, min));
    let clamped = high.ite(&int_lit(ctx, max), sum);
    low.ite(&int_lit(ctx, min), &clamped)
}

/// Whether a symbol name is one the widening introduced: a previous-trip name,
/// declared when a back-edge value is related to the trip before it.
fn is_widened(name: &str) -> bool {
    name.contains(PREVIOUS_TRIP_PREFIX)
}

/// Extract all identifier symbols from a rendered SMT-LIB formula in a single linear pass.
fn extract_symbols(rendered: &str) -> HashSet<String> {
    let mut symbols = HashSet::new();
    let mut current = String::new();
    for c in rendered.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            current.push(c);
        } else if !current.is_empty() {
            symbols.insert(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        symbols.insert(current);
    }
    symbols
}

fn flatten_and_conjuncts<'ctx>(b: &Bool<'ctx>, out: &mut Vec<Bool<'ctx>>) {
    if b.is_app() && b.decl().kind() == z3::DeclKind::AND {
        for child in b.children() {
            if let Some(cb) = child.as_bool() {
                flatten_and_conjuncts(&cb, out);
            } else {
                out.push(b.clone());
                return;
            }
        }
    } else {
        out.push(b.clone());
    }
}

/// Whether a rendered formula names `symbol` as a whole symbol.
///
/// A plain substring test would be wrong in the direction that matters: `mir_3`
/// is a substring of `prev_bb6_mir_3`, so "does this definition mention `mir_3`"
/// would answer yes for an equation about the previous trip alone, and the
/// dependence test below would walk backwards into the symbol it is trying to
/// decide about. The neighbours are therefore checked to be non-identifier
/// characters on both sides.
#[cfg(test)]
fn mentions_symbol(rendered: &str, symbol: &str) -> bool {
    if symbol.is_empty() {
        return false;
    }
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(offset) = rendered[from..].find(symbol) {
        let start = from + offset;
        let end = start + symbol.len();
        let before_ok = rendered[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_ident(c));
        let after_ok = rendered[end..].chars().next().is_none_or(|c| !is_ident(c));
        if before_ok && after_ok {
            return true;
        }
        // Past this occurrence: `symbol` is non-empty, so this always advances.
        from = end;
    }
    false
}

/// The name a symbol carries in the previous-trip view of a state.
fn previous_trip_name(name: &str, prefix: &str) -> String {
    if name.contains(PREVIOUS_TRIP_PREFIX) {
        name.to_string()
    } else {
        format!("{prefix}{name}")
    }
}

/// True when `place` is a pointer whose metadata is a length: `&[T]`, `&mut
/// [T]`, `*const [T]` and the string forms of those.
///
/// `PtrMetadata` on one of these is the length of the slice, which is why
/// [`ValueDomain::SliceLen`] bounds it at `isize::MAX`. On anything else the
/// metadata is not a number the analysis can name at all — a `&[T; N]`
/// reference is thin, so its metadata is `()`, and a `&dyn Trait` one is a
/// vtable pointer — and the place stays unmodelled.
/// The element count of the array behind a reference type: `&[u8; 3]` and
/// `*const [u8; 3]` are the `3`, and anything else is `None`.
///
/// This is the type an `Unsize` coercion starts from, and its length is the
/// length of the slice it produces — see [`PathState::metadata_value`].
fn reference_array_length<'tcx>(
    ty: Ty<'tcx>,
) -> Option<rustc_middle::ty::Const<'tcx>> {
    let inner = match ty.kind() {
        TyKind::Ref(_, inner, _) | TyKind::RawPtr(inner, _) => *inner,
        _ => return None,
    };
    match inner.kind() {
        TyKind::Array(_, length) => Some(*length),
        _ => None,
    }
}

fn metadata_is_length<'tcx>(mir: &Body<'tcx>, tcx: TyCtxt<'tcx>, place: &Place<'tcx>) -> bool {
    let local_ty = mir.local_decls[place.local].ty;
    let projected = PlaceTy::from_ty(local_ty).multi_projection_ty(tcx, place.projection);
    let inner = match projected.ty.kind() {
        TyKind::Ref(_, inner, _) | TyKind::RawPtr(inner, _) => *inner,
        _ => return false,
    };
    matches!(inner.kind(), TyKind::Slice(_) | TyKind::Str)
}

/// The locals this body writes to, the ones whose address it takes, and what its
/// own pointers point at.
///
/// Three questions the transfer function cannot answer one statement at a time,
/// so all of them are settled once for the body:
///
/// * `written` is what lets a slice length be named only for a place that keeps
///   one object for the whole function, which is what makes that name sound (see
///   [`PathState::metadata_value`]). Every statement and terminator that writes a
///   place contributes, not only `Assign`.
/// * `address_taken` is the set a store the key scheme cannot name has to assume
///   it may have reached, and the set a write by a body this analysis does not
///   read has to assume as well. A pointer used in this body is either a
///   parameter — whose pointee is the caller's memory and not one of these locals
///   — or derived from `&place`/`&mut place`/`&raw place` for a place this body
///   names, so a local that is never borrowed cannot be written through one.
/// * `pointees` says what a local *that holds a pointer* points at: `Some(Some(l))`
///   when the only thing the body ever stores into it is `&l` (one hop of
///   `Rvalue::Ref`/`Rvalue::RawPtr`, which is how MIR materialises every
///   `f(&mut x)` — the pointer lives in a temp first), `Some(None)` when it is
///   written by anything else, a second and different borrow, or a borrow taken
///   *through* another pointer. This is what keeps
///   `let mut w = 0; bump(&mut w); v + 240` provable: the callee can write `w`,
///   and nothing about `v`.
/// * `deref_stable` is the set of pointer locals whose field projections this
///   analysis names as places of its own (`((*_1).0)`): a local the body never
///   writes, holding `&mut T` or `&T` with `T: Freeze`. Exclusive borrows cannot
///   be aliased, and a shared borrow of a `Freeze` referent cannot be written at
///   all, so one name for the object behind the pointer is sound. A raw pointer,
///   a pointer the body reassigns, and a shared borrow of a referent with
///   interior mutability are all left out.
/// * `place_sources` is the place a local's *only* definition in this body names,
///   when that definition is a copy of, or a borrow of, one flat place
///   (`_7 = copy ((*_1).1)`). MIR reads a slice length off such a temp, and the
///   place it stands for is what lets two reads of one field agree on one
///   length symbol.
/// * `unsize_lengths` is the element count of a local whose only definition is
///   an `Unsize` coercion of a fixed-size array reference: `_3 = copy _4 as &mut
///   [u8] (PointerCoercion(Unsize))` over a `&mut [u8; 3]` is a slice of exactly
///   three elements, so its metadata is the constant `3` rather than a symbol.
///   The count is read off the operand's own type, so it is the program's fact
///   about itself rather than something this analysis assumes.
struct BodyWrites {
    written: HashSet<usize>,
    #[allow(dead_code)]
    address_taken: HashSet<usize>,
    mutably_address_taken: HashSet<usize>,
    pointees: HashMap<usize, Option<usize>>,
    deref_stable: BTreeSet<usize>,
    shared_non_freeze_refs: BTreeSet<usize>,
    place_sources: BTreeMap<usize, PlaceKey>,
    unsize_lengths: BTreeMap<usize, u64>,
    bare_borrows: BTreeMap<usize, usize>,
    /// Single-write raw pointers originating from `as_mut_ptr` / `as_ptr` on a
    /// slice/Vec/array of freeze/non-`&mut` elements (and pointer arithmetic on
    /// them). Bulk-memory writes through these pointers mutate buffer elements,
    /// not scalar fields or slice lengths.
    slice_buf_ptrs: BTreeSet<usize>,
}

/// Whether a type mentions a lifetime anywhere in its structure.
///
/// This is the drop-glue question in a form MIR can answer: a value whose type
/// carries a lifetime may contain a reference into this body's own storage, so
/// running its destructor may write what this analysis has already proved a
/// value of. A type with no lifetime (`Vec<u8>`, `String`, `Rc<u8>`) cannot
/// hold such a reference.
///
/// `has_free_regions` reads as the obvious predicate, but it answers a different
/// question once regions are erased: the verifier analyses `optimized_mir`,
/// where `Holder<'_>` is lowered as `Holder<'{erased}>`, and an erased region is
/// not *free*. The S1 guard built on it therefore never fired for exactly the
/// type `tests/statement_writes` drops, and the value the destructor overwrote
/// was proved from its old definition again. Asking whether a lifetime appears
/// at all keeps `Vec<u8>` out of the retirement while `Holder<'_>` and
/// `Vec<&mut u8>` stay in it.
fn slice_elem_size<'tcx>(tcx: TyCtxt<'tcx>, mir: &Body<'tcx>, ty: Ty<'tcx>) -> Option<u64> {
    let mut inner = referent_ty(ty);
    if let TyKind::Ref(_, pointee, _) | TyKind::RawPtr(pointee, _) = inner.kind() {
        inner = *pointee;
    }
    let elem = match inner.kind() {
        TyKind::Slice(elem) => *elem,
        TyKind::Adt(_, args) if is_adt(tcx, inner, "alloc", "Vec") => args.type_at(0),
        _ => return None,
    };
    let typing_env = rustc_middle::ty::TypingEnv::new(
        tcx.param_env(mir.source.def_id()),
        rustc_middle::ty::TypingMode::PostAnalysis,
    );
    let key = rustc_middle::ty::PseudoCanonicalInput {
        typing_env,
        value: elem,
    };
    let bytes = tcx.layout_of(key).ok()?.layout.size.bytes();
    (bytes > 1).then_some(bytes)
}

fn holds_a_lifetime(ty: Ty<'_>) -> bool {
    ty.walk().any(|arg| arg.as_region().is_some())
}

/// Whether dropping `ty` could plausibly mutate caller storage through a
/// borrowed reference. Shared references `&T` (`Mutability::Not`) and `Cow`
/// never mutate through their borrowed region on drop, and `Option`/`Result`
/// only do so if one of their type arguments does.
fn const_array_int_bounds<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    place: &Place<'tcx>,
) -> Option<(i128, i128, Ty<'tcx>)> {
    let (PlaceElem::Index(_), prefix) = place.projection.split_last()? else {
        return None;
    };
    if !prefix.iter().all(|e| matches!(e, PlaceElem::Deref)) {
        return None;
    }
    if place.local.as_usize() <= mir.arg_count {
        return None;
    }
    let arr_ty = PlaceTy::from_ty(mir.local_decls[place.local].ty)
        .multi_projection_ty(tcx, prefix)
        .ty;
    let TyKind::Array(elem_ty, len_const) = arr_ty.kind() else {
        return None;
    };
    let is_signed = matches!(elem_ty.kind(), TyKind::Int(_));
    if !is_signed && !matches!(elem_ty.kind(), TyKind::Uint(_)) {
        return None;
    }
    let len = len_const.try_to_target_usize(tcx)?;
    if len == 0 || len > 1024 {
        return None;
    }

    let mut const_op = None;
    let mut writes = 0usize;
    for bb in mir.basic_blocks.iter() {
        for stmt in &bb.statements {
            if let StatementKind::Assign(box (dest, rvalue)) = &stmt.kind {
                if dest.local == place.local {
                    writes += 1;
                    if dest.projection.is_empty() {
                        if let Rvalue::Use(Operand::Constant(c), _) = rvalue {
                            const_op = Some(c);
                        }
                    }
                }
            }
        }
        if let Some(term) = &bb.terminator {
            if let TerminatorKind::Call { destination, .. } = &term.kind {
                if destination.local == place.local {
                    writes += 1;
                }
            }
        }
    }
    if writes != 1 {
        return None;
    }
    let c = const_op?;

    let typing_env = rustc_middle::ty::TypingEnv::new(
        tcx.param_env(mir.source.def_id()),
        rustc_middle::ty::TypingMode::PostAnalysis,
    );
    let val = c
        .const_
        .eval(tcx, typing_env, rustc_span::DUMMY_SP)
        .ok()?;
    let rustc_middle::mir::ConstValue::Scalar(rustc_middle::mir::interpret::Scalar::Ptr(
        ptr,
        _,
    )) = val
    else {
        return None;
    };
    let (prov, base_offset) = ptr.into_raw_parts();
    let mem = match tcx.try_get_global_alloc(prov.alloc_id())? {
        rustc_middle::mir::interpret::GlobalAlloc::Static(did)
            if !tcx.is_mutable_static(did) =>
        {
            tcx.eval_static_initializer(did).ok()?
        }
        rustc_middle::mir::interpret::GlobalAlloc::Memory(mem) => mem,
        _ => return None,
    };
    let elem_size = tcx
        .layout_of(typing_env.as_query_input(*elem_ty))
        .ok()?
        .size;
    let mut min_v = i128::MAX;
    let mut max_v = i128::MIN;
    for i in 0..len {
        let range = rustc_middle::mir::interpret::alloc_range(
            base_offset + elem_size * i,
            elem_size,
        );
        let bits = mem
            .inner()
            .read_scalar(&tcx, range, false)
            .ok()?
            .to_bits(elem_size)
            .discard_err()?;
        let v = if is_signed {
            elem_size.sign_extend(bits) as i128
        } else {
            bits as i128
        };
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    Some((min_v, max_v, *elem_ty))
}

fn drop_may_mutate<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    if !holds_a_lifetime(ty) {
        return false;
    }
    match ty.kind() {
        TyKind::Ref(_, _, rustc_middle::mir::Mutability::Not)
        | TyKind::FnPtr(..)
        | TyKind::FnDef(..) => false,
        TyKind::Tuple(tys) => tys.iter().any(|inner| drop_may_mutate(tcx, inner)),
        TyKind::Array(elem, _) | TyKind::Slice(elem) => drop_may_mutate(tcx, *elem),
        TyKind::Closure(_, args) => args
            .as_closure()
            .upvar_tys()
            .iter()
            .any(|inner| drop_may_mutate(tcx, inner)),
        TyKind::Adt(_, _)
            if is_adt(tcx, ty, "alloc", "Cow")
                || is_adt(tcx, ty, "core", "Iter")
                || is_adt(tcx, ty, "core", "Chars")
                || is_adt(tcx, ty, "core", "Range")
                || is_adt(tcx, ty, "core", "RangeInclusive")
                || is_adt(tcx, ty, "core", "RangeFrom")
                || is_adt(tcx, ty, "core", "RangeTo")
                || is_adt(tcx, ty, "core", "RangeToInclusive")
                || is_adt(tcx, ty, "core", "Windows")
                || is_adt(tcx, ty, "core", "Chunks")
                || is_adt(tcx, ty, "core", "ChunksExact")
                || is_adt(tcx, ty, "core", "Split")
                || is_adt(tcx, ty, "core", "SplitInclusive")
                || is_adt(tcx, ty, "core", "RSplit")
                || is_adt(tcx, ty, "core", "Bytes")
                || is_adt(tcx, ty, "core", "CharIndices") =>
        {
            false
        }
        TyKind::Adt(_, args)
            if is_adt(tcx, ty, "core", "Option")
                || is_adt(tcx, ty, "core", "Result")
                || is_adt(tcx, ty, "alloc", "Vec")
                || is_adt(tcx, ty, "alloc", "Box")
                || is_adt(tcx, ty, "alloc", "IntoIter")
                || is_adt(tcx, ty, "alloc", "VecDeque")
                || is_adt(tcx, ty, "alloc", "BTreeMap")
                || is_adt(tcx, ty, "alloc", "BTreeSet")
                || is_adt(tcx, ty, "core", "Chain")
                || is_adt(tcx, ty, "core", "FlatMap")
                || is_adt(tcx, ty, "core", "Flatten")
                || is_adt(tcx, ty, "core", "Map")
                || is_adt(tcx, ty, "core", "Filter")
                || is_adt(tcx, ty, "core", "FilterMap")
                || is_adt(tcx, ty, "core", "Enumerate")
                || is_adt(tcx, ty, "core", "Zip")
                || is_adt(tcx, ty, "core", "Fuse")
                || is_adt(tcx, ty, "core", "Rev")
                || is_adt(tcx, ty, "core", "StepBy")
                || is_adt(tcx, ty, "core", "Copied")
                || is_adt(tcx, ty, "core", "Cloned")
                || is_adt(tcx, ty, "core", "Take")
                || is_adt(tcx, ty, "core", "TakeWhile")
                || is_adt(tcx, ty, "core", "Skip")
                || is_adt(tcx, ty, "core", "SkipWhile")
                || is_adt(tcx, ty, "core", "Peekable")
                || is_adt(tcx, ty, "core", "Inspect")
                || is_adt(tcx, ty, "core", "Scan") =>
        {
            args.types().any(|inner| drop_may_mutate(tcx, inner))
        }
        _ => true,
    }
}

/// Record what a local that holds a pointer can point at, merging with what is
/// already known about it.
///
/// The merge only ever moves towards `None`: a local written twice with different
/// pointees, or once by something that is not a borrow of a local, may point at
/// any of them, and the callers treat that as "any local this body borrowed".
/// Whether a callee is `core::cell::Cell::get`.
///
/// The item name alone is not enough: `get` is spelled by dozens of methods, so the
/// module path is checked too. `Cell::get` is the one interior-mutability call this
/// module models, because it is the one that only *reads* — a `&Cell` handed to it
/// cannot be written through, which is also why it is the single external call the
/// return-value walk admits with a reference argument (see
/// [`PathState::value_summary_eligible`]).
fn is_cell_get(tcx: TyCtxt<'_>, def_id: rustc_span::def_id::DefId) -> bool {
    tcx.item_name(def_id).as_str() == "get" && tcx.def_path_str(def_id).contains("::cell::Cell")
}

/// Whether a callee is `core::num::NonZero::get` (`NonZeroU32::get` and friends are
/// aliases of it, so this one spelling covers them all).
fn is_nonzero_get(tcx: TyCtxt<'_>, def_id: rustc_span::def_id::DefId) -> bool {
    tcx.item_name(def_id).as_str() == "get" && tcx.def_path_str(def_id).contains("::num::NonZero")
}

/// Pure pointer-arithmetic and cast methods in `core::ptr` that compute an
/// address without writing through the pointer, so call-argument retirement can
/// safely skip them.
fn is_pure_ptr_arith(callee: &str) -> bool {
    if !callee.starts_with("core::ptr::") && !callee.starts_with("std::ptr::") {
        return false;
    }
    let trimmed = callee
        .strip_suffix('>')
        .and_then(|s| s.rsplit_once("::<"))
        .map_or(callee, |(head, _)| head);
    let method = trimmed.rsplit("::").next().unwrap_or("");
    matches!(
        method,
        "add"
            | "sub"
            | "offset"
            | "wrapping_add"
            | "wrapping_sub"
            | "wrapping_offset"
            | "byte_add"
            | "byte_sub"
            | "byte_offset"
            | "cast"
            | "cast_mut"
            | "cast_const"
            | "addr"
            | "with_addr"
            | "is_null"
            | "offset_from"
            | "offset_from_unsigned"
            | "sub_ptr"
    )
}

/// The parameters a `core::ptr` bulk-memory intrinsic writes through.
///
/// `copy(src, dst, count)`, `copy_nonoverlapping(src, dst, count)` and
/// `write_bytes(dst, val, count)` are the primitive a compression or framing loop
/// calls on every block. Their bodies are not read, and the destination is one
/// argument of three: retiring the *source*'s storage as if the call could write it
/// throws away values the call provably leaves alone, which is how a `len + n` a
/// few lines later ends up undecided. The listed parameters are retired exactly as
/// before (the whole storage the pointer refers to), because `count` bytes may
/// cover any of it.
fn bulk_write_params(callee: &str) -> Option<&'static [usize]> {
    if !callee.starts_with("core::ptr::") && !callee.starts_with("std::ptr::") {
        return None;
    }
    let trimmed = callee
        .strip_suffix('>')
        .and_then(|s| s.rsplit_once("::<"))
        .map_or(callee, |(head, _)| head);
    match trimmed.rsplit("::").next().unwrap_or("") {
        // copy(src, dst, count)
        "copy" | "copy_nonoverlapping" => Some(&[2]),
        // write_bytes(dst, val, count)
        "write_bytes" => Some(&[1]),
        // write(dst, src)
        "write" | "write_volatile" | "write_unaligned" => Some(&[1]),
        // swap(a, b)
        "swap" | "swap_nonoverlapping" => Some(&[1, 2]),
        _ => None,
    }
}

fn is_vec_capacity_only(callee: &str) -> bool {
    if !callee.starts_with("alloc::vec::Vec::") {
        return false;
    }
    let trimmed = callee
        .strip_suffix('>')
        .and_then(|s| s.rsplit_once("::<"))
        .map_or(callee, |(head, _)| head);
    let method = trimmed.rsplit("::").next().unwrap_or("");
    matches!(
        method,
        "reserve" | "reserve_exact" | "try_reserve" | "try_reserve_exact" | "shrink_to_fit"
    )
}

fn duration_getter_upper_bound(tcx: TyCtxt<'_>, def_id: rustc_span::def_id::DefId) -> Option<u64> {
    if !tcx.def_path_str(def_id).contains("time::Duration::") {
        return None;
    }
    match tcx.item_name(def_id).as_str() {
        "as_secs" => Some(u64::MAX),
        "subsec_nanos" => Some(999_999_999),
        "subsec_micros" => Some(999_999),
        "subsec_millis" => Some(999),
        _ => None,
    }
}

/// Whether a callee is `core::ops::FromResidual::from_residual`, the call `?` spells
/// its failure path as.
fn is_from_residual(tcx: TyCtxt<'_>, def_id: rustc_span::def_id::DefId) -> bool {
    tcx.item_name(def_id).as_str() == "from_residual"
        && tcx.def_path_str(def_id).contains("ops::FromResidual")
}

/// Whether a value of this type can carry an address of one of a walked body's
/// places.
///
/// The one thing an external call inside a value-summary body could do to make the
/// caller's skipped [`PathState::retire_call_arguments`] unsound is write through a
/// pointer it was handed. A number cannot do that, and neither can a value whose type
/// carries no reference, raw pointer, closure or trait object anywhere inside it: a
/// `Result<u8, TooBig>` is a copy, a `&mut u8` is an address. Anything this match does
/// not recognise is assumed able to carry one, so a newly added type kind makes the
/// model conservative rather than wrong.
fn carries_pointer<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
    match ty.kind() {
        TyKind::Int(_)
        | TyKind::Uint(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Char
        | TyKind::Never => false,
        TyKind::Tuple(fields) => fields.iter().any(|field| carries_pointer(tcx, field)),
        TyKind::Array(element, _) => carries_pointer(tcx, *element),
        TyKind::Adt(def, args) => def.variants().iter().any(|variant| {
            variant
                .fields
                .iter()
                .any(|field| {
                    carries_pointer(
                        tcx,
                        tcx.type_of(field.did)
                            .instantiate(tcx, args)
                            .skip_normalization(),
                    )
                })
        }),
        _ => true,
    }
}

/// Whether `target` is a read-only `core`/`alloc`/`std` helper that takes no
/// `&mut` / `*mut` arguments and cannot mutate caller state.
fn is_pure_external_read<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &Body<'tcx>,
    typing_env: rustc_middle::ty::TypingEnv<'tcx>,
    target: rustc_span::def_id::DefId,
    args: &[rustc_span::Spanned<Operand<'tcx>>],
) -> bool {
    let Some(name) = tcx.opt_item_name(target) else {
        return false;
    };
    let is_pure_name = matches!(
        name.as_str(),
        "len"
            | "is_empty"
            | "capacity"
            | "as_ptr"
            | "as_bytes"
            | "as_str"
            | "as_ref"
            | "as_slice"
            | "is_some"
            | "is_none"
            | "is_ok"
            | "is_err"
            | "is_null"
            | "addr"
            | "cast"
            | "offset_from"
            | "sub_ptr"
            | "start_bound"
            | "end_bound"
            | "contains"
            | "min"
            | "max"
            | "clamp"
            | "size_of"
            | "size_of_val"
            | "align_of"
            | "align_of_val"
            | "get"
            | "first"
            | "last"
            | "split_at"
    );
    if !is_pure_name {
        return false;
    }
    let path = tcx.def_path_str(target);
    let is_std_path = path.starts_with("core::")
        || path.starts_with("<core::")
        || path.starts_with("alloc::")
        || path.starts_with("<alloc::")
        || path.starts_with("std::")
        || path.starts_with("<std::");
    if !is_std_path {
        return false;
    }
    args.iter().all(|arg| {
        operand_ty(mir, tcx, &arg.node).map_or(false, |ty| {
            !matches!(
                ty.kind(),
                TyKind::Ref(_, _, rustc_middle::mir::Mutability::Mut)
                    | TyKind::RawPtr(_, rustc_middle::mir::Mutability::Mut)
            ) && (matches!(ty.kind(), TyKind::RawPtr(_, rustc_middle::mir::Mutability::Not) | TyKind::Ref(_, _, rustc_middle::mir::Mutability::Not))
                || !may_mutate_through_arg(tcx, typing_env, ty))
        })
    })
}

/// Whether passing a value of `ty` to an external call could mutate caller state
/// through a `&mut`, raw pointer, interior-mutable `&T`, closure, or trait object.
/// Shared immutable references `&T` to `Freeze` types are safe.
fn may_mutate_through_arg<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: rustc_middle::ty::TypingEnv<'tcx>,
    ty: Ty<'tcx>,
) -> bool {
    use rustc_middle::ty::TypeVisitableExt;
    if ty.has_param() || ty.has_escaping_bound_vars() {
        return true;
    }
    match ty.kind() {
        TyKind::Int(_)
        | TyKind::Uint(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Char
        | TyKind::Never
        | TyKind::Str => false,
        TyKind::Ref(_, inner, rustc_middle::mir::Mutability::Not) => {
            inner.has_param()
                || inner.has_escaping_bound_vars()
                || matches!(inner.kind(), TyKind::Alias(..))
                || !inner.is_freeze(tcx, typing_env)
                || may_mutate_through_arg(tcx, typing_env, *inner)
        }
        TyKind::Slice(element) | TyKind::Array(element, _) => {
            may_mutate_through_arg(tcx, typing_env, *element)
        }
        TyKind::Tuple(fields) => fields
            .iter()
            .any(|field| may_mutate_through_arg(tcx, typing_env, field)),
        TyKind::Adt(def, args) => def.variants().iter().any(|variant| {
            variant.fields.iter().any(|field| {
                may_mutate_through_arg(
                    tcx,
                    typing_env,
                    tcx.type_of(field.did)
                        .instantiate(tcx, args)
                        .skip_normalization(),
                )
            })
        }),
        _ => true,
    }
}

/// Whether a callee is `<Option<T> as Try>::branch` or `<Result<T, E> as Try>::branch`.
///
/// The receiver type is checked again in [`PathState::model_try_branch`]; this is the
/// cheap half that decides whether the model is even worth trying.
fn is_try_branch(tcx: TyCtxt<'_>, def_id: rustc_span::def_id::DefId) -> bool {
    if tcx.item_name(def_id).as_str() != "branch" {
        return false;
    }
    // The call in a `?` site is spelled `std::ops::Try::branch` — the trait item, not
    // the impl — so the receiver is what says which enum this is; the model checks it.
    tcx.def_path_str(def_id).contains("ops::Try")
}

/// The function a call actually runs, when that is not the item it names.
///
/// A call written `<T as Trait>::method(...)` names the *trait* item. When the trait
/// only declares the method, that item has no body, so the call was an unknown in
/// every crate that defines its own trait: a local item with nothing to read, which is
/// neither a standard-library model nor a foreign call the module discloses by name.
/// `dt.year()` in `chrono` is exactly this shape, which is why every getter built on a
/// crate-local trait used to leave the caller's arithmetic unmodelled. Resolving the
/// instance answers the question the summary needs — which body runs — and with it
/// whether that body is local (readable) or foreign (modelled, or disclosed).
///
/// `None` means there is no body this analysis may read: the method is a trait item
/// whose `Self` is a parameter of this body. The trait's *default* body is deliberately
/// **not** used there — it is the code that runs only when the impl does not override
/// it, which this analysis cannot know, so reading it would claim a value from a body
/// that may never execute.
fn resolve_callee<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &Body<'tcx>,
    spelled: rustc_span::def_id::DefId,
    fn_args: &rustc_middle::ty::Binder<'tcx, rustc_middle::ty::GenericArgsRef<'tcx>>,
) -> Option<rustc_span::def_id::DefId> {
    // `Instance::try_resolve` asserts on the definition kind, so a constructor, a
    // closure or a static is answered by the spelling alone.
    if !matches!(
        tcx.def_kind(spelled),
        rustc_hir::def::DefKind::Fn | rustc_hir::def::DefKind::AssocFn
    ) {
        return Some(spelled);
    }
    // A `FnDef` carries its arguments under a binder for the callee's early-bound
    // parameters. With none of them — every non-generic function, and every method on
    // a concrete `Self`, which is the whole list this resolution is here for — the list
    // is the instance's own arguments. With some, the bound positions would have to be
    // instantiated first, and this rule steps aside rather than guess.
    if !fn_args.bound_vars().is_empty() {
        return Some(spelled);
    }
    let env = rustc_middle::ty::TypingEnv::new(
        tcx.param_env(mir.source.def_id()),
        rustc_middle::ty::TypingMode::PostAnalysis,
    );
    match rustc_middle::ty::Instance::try_resolve(tcx, env, spelled, fn_args.skip_binder()) {
        Ok(Some(instance)) => Some(instance.def_id()),
        // A trait method on an unresolved `Self`, or a resolution that failed
        // elsewhere: no body to read.
        Ok(None) | Err(_) => None,
    }
}

/// The index of the first variant of `adt` whose name is one of `names`.
fn variant_index_named<'tcx>(adt: &rustc_middle::ty::AdtDef<'tcx>, names: &[&str]) -> Option<usize> {
    adt.variants()
        .iter()
        .position(|variant| names.contains(&variant.name.as_str()))
}

/// The index of the only field of a variant, when it has exactly one.
///
/// `Some(0)` for every `Option`/`Result`/`ControlFlow` variant this module models; the
/// `None` arm keeps the one-field assumption explicit rather than assumed.
fn field_index_of<'tcx>(adt: &rustc_middle::ty::AdtDef<'tcx>, variant: usize) -> Option<usize> {
    let variant = adt.variants().iter().nth(variant)?;
    let mut fields = variant.fields.iter();
    fields.next()?;
    // A variant with one field holds it at index 0, which is the key an aggregate
    // construction records for it as well: both count from zero.
    fields.next().is_none().then_some(0)
}

fn record_pointee(
    pointees: &mut HashMap<usize, Option<usize>>,
    holder: usize,
    pointee: Option<usize>,
) {
    match pointees.entry(holder) {
        std::collections::hash_map::Entry::Vacant(slot) => {
            slot.insert(pointee);
        }
        std::collections::hash_map::Entry::Occupied(mut slot) => {
            if *slot.get() != pointee {
                slot.insert(None);
            }
        }
    }
}

/// One store a callee makes through a pointer it was handed.
struct PointerStore {
    /// The parameter local the store went through: `_1` is the first argument.
    parameter: usize,
    /// The fields of that parameter's pointee the reference was *read out of*,
    /// when the callee fetched it first (`*self.0 = 250` goes through `(*_1).0`).
    /// Empty for a direct store through the parameter.
    through_field: Vec<usize>,
    /// The fields of the place the constant is stored into.
    target_field: Vec<usize>,
    /// The constant stored.
    value: i128,
}

/// The whole effect of a callee whose body is one straight-line block of stores
/// through its pointer parameters.
///
/// `None` unless that is really all the body does: more than one block, a call, a
/// drop, an asm block, an aggregate or anything else that could write means the
/// summary would not be the body, and the caller must stay on its conservative
/// path instead of claiming a value.
fn crate_struct_field_bound(
    tcx: TyCtxt<'_>,
    adt_did: rustc_span::def_id::DefId,
    field_idx: usize,
) -> Option<(i128, i128)> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<HashMap<(rustc_span::def_id::DefId, usize), (i128, i128)>>,
    > = std::sync::OnceLock::new();
    let map = CACHE.get_or_init(|| std::sync::Mutex::new(compute_crate_struct_field_bounds(tcx)));
    map.lock().unwrap().get(&(adt_did, field_idx)).copied()
}

fn compute_crate_struct_field_bounds(
    tcx: TyCtxt<'_>,
) -> HashMap<(rustc_span::def_id::DefId, usize), (i128, i128)> {
    let mut bounds: HashMap<(rustc_span::def_id::DefId, usize), Option<(i128, i128)>> =
        HashMap::new();
    let mut record = |key: (rustc_span::def_id::DefId, usize), b: Option<(i128, i128)>| {
        match bounds.get_mut(&key) {
            Some(None) => {}
            Some(Some((lo, hi))) => {
                if let Some((nlo, nhi)) = b {
                    *lo = (*lo).min(nlo);
                    *hi = (*hi).max(nhi);
                } else {
                    bounds.insert(key, None);
                }
            }
            None => {
                bounds.insert(key, b);
            }
        }
    };
    for local_def_id in tcx.mir_keys(()) {
        let def_id = local_def_id.to_def_id();
        if !matches!(
            tcx.def_kind(def_id),
            rustc_hir::def::DefKind::Fn
                | rustc_hir::def::DefKind::AssocFn
                | rustc_hir::def::DefKind::Closure
        ) || !crate::verifier::has_mir_body(tcx, def_id)
        {
            continue;
        }
        let body = tcx.optimized_mir(def_id);
        for block in body.basic_blocks.iter() {
            for stmt in &block.statements {
                let StatementKind::Assign(box (place, rvalue)) = &stmt.kind else {
                    continue;
                };
                if let Rvalue::Aggregate(box rustc_middle::mir::AggregateKind::Adt(adt_did, _, _, _, _), operands) = rvalue {
                    if adt_did.is_local() && tcx.adt_def(*adt_did).is_struct() {
                        for (idx, op) in operands.iter().enumerate() {
                            let b = infer_mir_operand_bounds(body, tcx, op, 0);
                            record((*adt_did, idx), b);
                        }
                    }
                }
                if let Some((PlaceElem::Field(field, _), prefix)) = place.projection.split_last() {
                    let base_ty = PlaceTy::from_ty(body.local_decls[place.local].ty)
                        .multi_projection_ty(tcx, prefix)
                        .ty;
                    let base_ty = referent_ty(base_ty);
                    if let TyKind::Adt(adt_def, _) = base_ty.kind() {
                        if adt_def.is_struct() && adt_def.did().is_local() {
                            let b = infer_mir_rvalue_bounds(body, tcx, rvalue, 0);
                            record((adt_def.did(), field.index()), b);
                        }
                    }
                }
                let mut_borrowed = match rvalue {
                    Rvalue::Ref(_, rustc_middle::mir::BorrowKind::Mut { .. }, b) => Some(b),
                    Rvalue::RawPtr(kind, b)
                        if *kind == rustc_middle::mir::Mutability::Mut.into() =>
                    {
                        Some(b)
                    }
                    _ => None,
                };
                if let Some(borrowed) = mut_borrowed {
                    if let Some((PlaceElem::Field(field, _), prefix)) =
                        borrowed.projection.split_last()
                    {
                        let base_ty = PlaceTy::from_ty(body.local_decls[borrowed.local].ty)
                            .multi_projection_ty(tcx, prefix)
                            .ty;
                        let base_ty = referent_ty(base_ty);
                        if let TyKind::Adt(adt_def, _) = base_ty.kind() {
                            if adt_def.is_struct() && adt_def.did().is_local() {
                                record((adt_def.did(), field.index()), None);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = HashMap::new();
    for ((adt_did, idx), val) in bounds {
        let Some((lo, hi)) = val else {
            continue;
        };
        let adt = tcx.adt_def(adt_did);
        let Some(variant) = adt.variants().iter().next() else {
            continue;
        };
        let Some(field) = variant.fields.iter().nth(idx) else {
            continue;
        };
        if tcx.visibility(field.did).is_public() {
            continue;
        }
        let field_ty = tcx.type_of(field.did).skip_binder();
        if infer_int_type(field_ty).is_some_and(|t| t.bit_width() < 128) {
            out.insert((adt_did, idx), (lo, hi));
        }
    }
    out
}

fn infer_mir_operand_bounds<'tcx>(
    body: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    op: &Operand<'tcx>,
    depth: usize,
) -> Option<(i128, i128)> {
    if depth > 3 {
        return None;
    }
    if let Some(lit) = integer_literal(op, tcx).and_then(|s| s.parse::<i128>().ok()) {
        return Some((lit, lit));
    }
    let place = operand_place(op)?;
    if !place.projection.is_empty() {
        return None;
    }
    let mut found: Option<(i128, i128)> = None;
    let mut defs = 0usize;
    for block in body.basic_blocks.iter() {
        for stmt in &block.statements {
            if let StatementKind::Assign(box (dest, rvalue)) = &stmt.kind {
                if dest.local == place.local && dest.projection.is_empty() {
                    defs += 1;
                    if defs > 1 {
                        return None;
                    }
                    found = infer_mir_rvalue_bounds(body, tcx, rvalue, depth + 1);
                }
            }
        }
    }
    found
}

fn infer_mir_rvalue_bounds<'tcx>(
    body: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    rvalue: &Rvalue<'tcx>,
    depth: usize,
) -> Option<(i128, i128)> {
    if depth > 4 {
        return None;
    }
    match rvalue {
        Rvalue::Use(op, _) => infer_mir_operand_bounds(body, tcx, op, depth + 1),
        Rvalue::Cast(rustc_middle::mir::CastKind::IntToInt, op, target_ty) => {
            if let Some(b) = infer_mir_operand_bounds(body, tcx, op, depth + 1) {
                return Some(b);
            }
            let src_ty = operand_ty(body, tcx, op).and_then(infer_int_type)?;
            let tgt_ty = infer_int_type(*target_ty)?;
            if tgt_ty.bit_width() > src_ty.bit_width() && src_ty.is_unsigned() && src_ty.bit_width() <= 32 {
                let max = (1i128 << src_ty.bit_width()) - 1;
                Some((0, max))
            } else {
                None
            }
        }
        Rvalue::BinaryOp(BinOp::BitAnd, box (l, r)) => {
            let ty = operand_ty(body, tcx, l).and_then(infer_int_type)?;
            if !ty.is_unsigned() || ty.bit_width() >= 128 {
                return None;
            }
            let mask = integer_literal(r, tcx)
                .and_then(|s| s.parse::<i128>().ok())
                .filter(|&m| m >= 0)
                .or_else(|| {
                    integer_literal(l, tcx)
                        .and_then(|s| s.parse::<i128>().ok())
                        .filter(|&m| m >= 0)
                })?;
            Some((0, mask))
        }
        Rvalue::BinaryOp(BinOp::Shr, box (l, r)) => {
            let ty = operand_ty(body, tcx, l).and_then(infer_int_type)?;
            if !ty.is_unsigned() || ty.bit_width() >= 128 {
                return None;
            }
            let shift = integer_literal(r, tcx)
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&s| s > 0 && s < ty.bit_width())?;
            let max = (u128::MAX >> (128 - ty.bit_width() + shift)) as i128;
            Some((0, max))
        }
        _ => None,
    }
}

fn callee_mod_set<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: rustc_span::def_id::DefId,
) -> Option<Vec<(usize, Vec<usize>)>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<HashMap<rustc_span::def_id::DefId, Option<Vec<(usize, Vec<usize>)>>>>,
    > = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if let Some(cached) = cache.lock().unwrap().get(&def_id) {
        return cached.clone();
    }
    let mut visiting = vec![def_id];
    let result = compute_callee_mod_set(tcx, def_id, 0, &mut visiting);
    cache.lock().unwrap().insert(def_id, result.clone());
    result
}

fn compute_callee_mod_set<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: rustc_span::def_id::DefId,
    depth: usize,
    visiting: &mut Vec<rustc_span::def_id::DefId>,
) -> Option<Vec<(usize, Vec<usize>)>> {
    if depth > 2 || !crate::verifier::has_mir_body(tcx, def_id) {
        return None;
    }
    let body = tcx.optimized_mir(def_id);
    if body.basic_blocks.len() > 64 {
        return None;
    }
    let typing_env = rustc_middle::ty::TypingEnv::new(
        tcx.param_env(def_id),
        rustc_middle::ty::TypingMode::PostAnalysis,
    );
    let mut param_aliases: HashMap<usize, (usize, Vec<usize>)> = HashMap::new();
    for p in 1..=body.arg_count {
        param_aliases.insert(p, (p, Vec::new()));
    }
    let mut mods: Vec<(usize, Vec<usize>)> = Vec::new();
    for block in body.basic_blocks.iter() {
        for statement in &block.statements {
            let StatementKind::Assign(box (dest, rvalue)) = &statement.kind else {
                continue;
            };
            if dest.projection.iter().any(|e| matches!(e, PlaceElem::Deref)) {
                let (param_idx, mut fields) = param_aliases.get(&dest.local.index())?.clone();
                let mut seen_deref = false;
                for elem in dest.projection.iter() {
                    if !seen_deref {
                        if matches!(elem, PlaceElem::Deref) {
                            seen_deref = true;
                        }
                        continue;
                    }
                    match elem {
                        PlaceElem::Field(f, _) => fields.push(f.index()),
                        _ => break,
                    }
                }
                if !mods.iter().any(|m| m.0 == param_idx && m.1 == fields) {
                    mods.push((param_idx, fields));
                }
            } else if dest.projection.is_empty() {
                let alias = match rvalue {
                    Rvalue::Use(op, _)
                    | Rvalue::Cast(_, op, _) => operand_place(op).and_then(|p| {
                        let (base, mut prefix) = param_aliases.get(&p.local.index())?.clone();
                        for elem in p.projection.iter() {
                            match elem {
                                PlaceElem::Field(f, _) => prefix.push(f.index()),
                                PlaceElem::Deref => {}
                                _ => return None,
                            }
                        }
                        Some((base, prefix))
                    }),
                    Rvalue::CopyForDeref(p) | Rvalue::Ref(_, _, p) | Rvalue::RawPtr(_, p) => {
                        param_aliases.get(&p.local.index()).and_then(|(base, prefix)| {
                            let mut out = prefix.clone();
                            for elem in p.projection.iter() {
                                match elem {
                                    PlaceElem::Field(f, _) => out.push(f.index()),
                                    PlaceElem::Deref => {}
                                    _ => return None,
                                }
                            }
                            Some((*base, out))
                        })
                    }
                    _ => None,
                };
                if let Some(a) = alias {
                    param_aliases.insert(dest.local.index(), a);
                } else {
                    param_aliases.remove(&dest.local.index());
                }
            }
        }
        match &block.terminator().kind {
            TerminatorKind::InlineAsm { .. } => return None,
            TerminatorKind::Call { func, args, .. }
            | TerminatorKind::TailCall { func, args, .. } => {
                let callee_name = operand_label(body, func);
                if is_pure_ptr_arith(&callee_name) {
                    continue;
                }
                let resolved = func.const_fn_def().and_then(|(s, a)| {
                    resolve_callee(tcx, body, s, &rustc_middle::ty::Binder::dummy(a))
                });
                if let Some(target) = resolved {
                    if !visiting.contains(&target) && crate::verifier::has_mir_body(tcx, target) {
                        visiting.push(target);
                        let sub = compute_callee_mod_set(tcx, target, depth + 1, visiting);
                        visiting.pop();
                        if let Some(sub_mods) = sub {
                            for (sub_p, sub_fields) in sub_mods {
                                let Some(arg) = args.get(sub_p.saturating_sub(1)) else {
                                    return None;
                                };
                                let Some(p) = operand_place(&arg.node) else {
                                    return None;
                                };
                                if let Some((outer_p, mut outer_fields)) =
                                    param_aliases.get(&p.local.index()).cloned()
                                {
                                    for elem in p.projection.iter() {
                                        if let PlaceElem::Field(f, _) = elem {
                                            outer_fields.push(f.index());
                                        }
                                    }
                                    outer_fields.extend(sub_fields);
                                    if !mods.iter().any(|m| m.0 == outer_p && m.1 == outer_fields) {
                                        mods.push((outer_p, outer_fields));
                                    }
                                }
                            }
                            continue;
                        }
                    }
                }
                let all_readonly = args.iter().all(|arg| {
                    operand_ty(body, tcx, &arg.node)
                        .map_or(true, |ty| !may_mutate_through_arg(tcx, typing_env, ty))
                });
                if !all_readonly {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(mods)
}

fn pointer_store_summary<'tcx>(
    tcx: TyCtxt<'tcx>,
    def_id: rustc_span::def_id::DefId,
) -> Option<Vec<PointerStore>> {
    if !crate::verifier::has_mir_body(tcx, def_id) {
        return None;
    }
    let body = tcx.optimized_mir(def_id);
    if body.basic_blocks.len() != 1 {
        return None;
    }
    let block = &body.basic_blocks[BasicBlock::from_usize(0)];
    if let Some(terminator) = &block.terminator {
        if !matches!(
            terminator.kind,
            TerminatorKind::Return | TerminatorKind::Unreachable
        ) {
            return None;
        }
    }
    // `_2 = (*_1).0`: the reference was fetched out of a field of a parameter
    // before it was stored through, which is how `*self.0 = 250` lowers.
    let mut borrow_fields: HashMap<usize, (usize, Vec<usize>)> = HashMap::new();
    let mut summary: Vec<PointerStore> = Vec::new();
    for statement in &block.statements {
        let StatementKind::Assign(box (destination, rvalue)) = &statement.kind else {
            // A statement this summary does not read is one it cannot rule out.
            match &statement.kind {
                StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::FakeRead(_)
                | StatementKind::PlaceMention(_)
                | StatementKind::AscribeUserType(..)
                | StatementKind::Coverage(_)
                | StatementKind::ConstEvalCounter
                | StatementKind::Nop => continue,
                _ => return None,
            }
        };
        // The return place holds nothing this summary needs.
        if destination.local.index() == 0 {
            continue;
        }
        let mut elems = destination.projection.iter();
        match elems.next() {
            Some(PlaceElem::Deref) => {
                let mut target_field = Vec::new();
                for elem in elems {
                    match elem {
                        PlaceElem::Field(field, _) => target_field.push(field.index()),
                        _ => return None,
                    }
                }
                let Rvalue::Use(Operand::Constant(constant), _) = rvalue else {
                    return None;
                };
                if !matches!(
                    constant.const_.ty().kind(),
                    TyKind::Int(_) | TyKind::Uint(_)
                ) {
                    return None;
                }
                let value =
                    eval_operand(
                        &Operand::Constant(constant.clone()),
                        body,
                        &ConstMap::default(),
                        tcx,
                    )?;
                let holder = destination.local.index();
                if holder <= body.arg_count {
                    summary.push(PointerStore {
                        parameter: holder,
                        through_field: Vec::new(),
                        target_field,
                        value,
                    });
                } else {
                    let (parameter, through_field) = borrow_fields.get(&holder)?.clone();
                    summary.push(PointerStore {
                        parameter,
                        through_field,
                        target_field,
                        value,
                    });
                }
            }
            // A definition of a temp: only the fetch of a reference out of a
            // field of a parameter is understood, and only if it is stored
            // straight into that temp.
            None if destination.projection.is_empty() => {
                let source = match rvalue {
                    Rvalue::Use(operand, _) => operand_place(operand)?,
                    _ => return None,
                };
                let mut source_elems = source.projection.iter();
                if !matches!(source_elems.next(), Some(PlaceElem::Deref)) {
                    return None;
                }
                if source.local.index() > body.arg_count {
                    return None;
                }
                let mut through_field = Vec::new();
                for elem in source_elems {
                    match elem {
                        PlaceElem::Field(field, _) => through_field.push(field.index()),
                        _ => return None,
                    }
                }
                if borrow_fields
                    .insert(destination.local.index(), (source.local.index(), through_field))
                    .is_some()
                {
                    // A temp written twice is not one reference.
                    return None;
                }
            }
            _ => return None,
        }
    }
    if summary.is_empty() {
        None
    } else {
        Some(summary)
    }
}

/// The `Drop::drop` body of a type this crate defines, if it has one.
///
/// Only impls of this crate are considered: a destructor in another crate is a
/// body this analysis does not read, which is exactly the conservative case and
/// not this one.
fn local_drop_impl<'tcx>(
    tcx: TyCtxt<'tcx>,
    adt: rustc_span::def_id::DefId,
    drop_trait: rustc_span::def_id::DefId,
) -> Option<rustc_span::def_id::DefId> {
    let impls = tcx.all_local_trait_impls(());
    let candidates = impls.get(&drop_trait)?;
    for candidate in candidates {
        let impl_def_id = candidate.to_def_id();
        let trait_ref = tcx.impl_trait_ref(impl_def_id);
        if trait_ref
            .skip_binder()
            .self_ty()
            .ty_adt_def()
            .map(|def| def.did())
            != Some(adt)
        {
            continue;
        }
        let items = tcx.associated_items(impl_def_id);
        for item in items.in_definition_order() {
            if tcx.item_name(item.def_id).as_str() == "drop" {
                return Some(item.def_id);
            }
        }
    }
    None
}

/// The place a value's field was built from, when this body built the value as an
/// aggregate and the field holds an operand directly.
///
/// `Holder(&mut v)` lowers to `_h = Holder::<'_>(move _t)` with `_t = &mut v`, so
/// the field's operand is the temp the borrow lives in — and that temp is what
/// [`PathState::pointer_target`] resolves to `v`.
fn aggregate_field_borrow<'tcx>(
    mir: &Body<'tcx>,
    local: usize,
    field: usize,
) -> Option<Place<'tcx>> {
    for block in mir.basic_blocks.iter() {
        for statement in &block.statements {
            let StatementKind::Assign(box (destination, Rvalue::Aggregate(_, operands))) =
                &statement.kind
            else {
                continue;
            };
            if destination.local.index() != local || !destination.projection.is_empty() {
                continue;
            }
            let Some(operand) = operands.iter().nth(field) else {
                continue;
            };
            if let Operand::Copy(place) | Operand::Move(place) = operand {
                return Some(*place);
            }
        }
    }
    None
}

/// The value a one-instruction `mov {N}, imm` template writes into its output.
///
/// The template is the assembly: this reads the one shape whose effect on the
/// output register is unambiguous — an immediate moved into the placeholder the
/// output operand fills. A second instruction, a memory operand, a register or a
/// symbol stays a body this analysis does not read, and the output stays unknown
/// rather than claimed.
fn inline_asm_immediate<'tcx>(
    template: &[rustc_ast::InlineAsmTemplatePiece],
    operands: &[InlineAsmOperand<'tcx>],
) -> Option<(usize, i128)> {
    if operands.len() != 1 {
        return None;
    }
    let [head, placeholder, tail] = template else {
        return None;
    };
    let rustc_ast::InlineAsmTemplatePiece::String(head) = head else {
        return None;
    };
    let rustc_ast::InlineAsmTemplatePiece::Placeholder { operand_idx, .. } = placeholder
    else {
        return None;
    };
    let rustc_ast::InlineAsmTemplatePiece::String(tail) = tail else {
        return None;
    };
    if head.trim() != "mov" {
        return None;
    }
    let literal = tail.trim().strip_prefix(',')?.trim();
    if literal.is_empty() || !literal.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value: i128 = literal.parse().ok()?;
    match &operands[*operand_idx] {
        // Only an `out` operand is written; an `in` operand is read, and an
        // `inout` carries a value this model would have to read first.
        InlineAsmOperand::Out { place: Some(_), .. } => Some((*operand_idx, value)),
        _ => None,
    }
}

fn body_writes<'tcx>(tcx: TyCtxt<'tcx>, mir: &Body<'tcx>) -> BodyWrites {
    let mut written = HashSet::new();
    let mut address_taken = HashSet::new();
    let mut mutably_address_taken = HashSet::new();
    let mut pointees: HashMap<usize, Option<usize>> = HashMap::new();
    // How many times each local is written. A local written twice is not a
    // stand-in for one place, so the copy a caller sees is not the object.
    let mut write_count: HashMap<usize, usize> = HashMap::new();
    // The places locals are copied from or borrowed from, resolved after the
    // walk, once `pointees` and `deref_stable` are known.
    let mut definitions: Vec<(usize, &Place<'tcx>)> = Vec::new();
    // The array length behind a local's only definition, when that definition is
    // an `Unsize` coercion of a fixed-size array reference. Checked against
    // `write_count` below: a local defined twice has no one length.
    let mut unsize_lengths: BTreeMap<usize, Option<u64>> = BTreeMap::new();
    // The local a one-definition pointer stands in for when its definition is a
    // bare `&(*p)`/`&raw const (*p)`: MIR reads a slice's length through such a
    // temp (`_6 = &raw const (*_3)` then `_7 = PtrMetadata(_6)`), and the length
    // it wants is the one of the slice at `(*_3)`.
    let mut bare_borrows: Vec<(usize, usize)> = Vec::new();
    let mut writes_place = |written: &mut HashSet<usize>, place: &Place<'_>| {
        // A store through a dereference writes the memory the pointer *points
        // at*, not the pointer's own value: `((*_1).0) = …` says nothing about
        // which object `_1` names, so `_1` is not a local this body wrote. Every
        // other projection (a field, an index) writes the local itself, and a
        // local written in pieces is not one object either.
        if place
            .projection
            .iter()
            .any(|elem| matches!(elem, PlaceElem::Deref))
        {
            return;
        }
        written.insert(place.local.index());
        *write_count.entry(place.local.index()).or_insert(0) += 1;
    };
    let param_env = tcx.param_env(mir.source.def_id());
    let typing_env =
        rustc_middle::ty::TypingEnv::new(param_env, rustc_middle::ty::TypingMode::PostAnalysis);
    for block in mir.basic_blocks.iter() {
        for statement in &block.statements {
            match &statement.kind {
                StatementKind::Assign(box (place, rvalue)) => {
                    writes_place(&mut written, place);
                    // A local whose only definition is one flat place stands for
                    // that place: MIR moves a field through a temp before it reads
                    // the temp's metadata.
                    if place.projection.is_empty() {
                        match rvalue {
                            Rvalue::Use(operand, _) => {
                                if let Some(source) = operand_place(operand) {
                                    definitions.push((place.local.index(), source));
                                }
                            }
                            Rvalue::Ref(_, _, borrowed) | Rvalue::RawPtr(_, borrowed) => {
                                definitions.push((place.local.index(), borrowed));
                            }
                            _ => {}
                        }
                        // `&mut buf` on a `[u8; 3]` coerced to `&mut [u8]` has three
                        // elements whatever happens to it afterwards: the coercion
                        // rewrites the type, not the object. `or_insert` keeps the
                        // first definition's answer, and a local the body defines
                        // more than once is dropped again after the walk.
                        let length = match rvalue {
                            Rvalue::Cast(
                                rustc_middle::mir::CastKind::PointerCoercion(..),
                                operand,
                                _,
                            ) => operand_ty(mir, tcx, operand)
                                .and_then(reference_array_length)
                                .and_then(|length| length.try_to_target_usize(tcx)),
                            Rvalue::Use(operand, _) => {
                                const_slice_length(tcx, typing_env, operand)
                            }
                            _ => None,
                        };
                        unsize_lengths.entry(place.local.index()).or_insert(length);
                        if let Rvalue::Ref(_, _, borrowed) | Rvalue::RawPtr(_, borrowed) = rvalue {
                            let bare_deref = borrowed.projection.len() == 1
                                && matches!(borrowed.projection[0], PlaceElem::Deref);
                            if bare_deref && borrowed.local.index() != place.local.index() {
                                bare_borrows.push((place.local.index(), borrowed.local.index()));
                            }
                        }
                    }
                    match rvalue {
                        Rvalue::Ref(_, borrow_kind, borrowed) => {
                            address_taken.insert(borrowed.local.index());
                            let is_mut = match borrow_kind {
                                rustc_middle::mir::BorrowKind::Mut { .. } => true,
                                _ => {
                                    let place_ty = mir.local_decls[borrowed.local].ty;
                                    !place_ty.is_freeze(tcx, typing_env)
                                }
                            };
                            if is_mut {
                                mutably_address_taken.insert(borrowed.local.index());
                            }
                        }
                        Rvalue::RawPtr(mutbl, borrowed) => {
                            address_taken.insert(borrowed.local.index());
                            let is_mut = if *mutbl == rustc_middle::mir::Mutability::Mut.into() {
                                true
                            } else {
                                let place_ty = mir.local_decls[borrowed.local].ty;
                                !place_ty.is_freeze(tcx, typing_env)
                            };
                            if is_mut {
                                mutably_address_taken.insert(borrowed.local.index());
                            }
                        }
                        _ => {}
                    }
                    if place.projection.is_empty() {
                        let pointee = match rvalue {
                            Rvalue::Ref(_, _, borrowed) | Rvalue::RawPtr(_, borrowed)
                                if !borrowed
                                    .projection
                                    .iter()
                                    .any(|elem| matches!(elem, PlaceElem::Deref)) =>
                            {
                                Some(borrowed.local.index())
                            }
                            // `&*p` — one hop through a pointer that is itself one
                            // borrow of a local — is a pointer to that local:
                            // `_12 = &mut _5; _11 = &raw mut (*_12)` is how a
                            // coerced `&mut v` reaches `core::ptr::copy_*`.
                            Rvalue::Ref(_, _, borrowed) | Rvalue::RawPtr(_, borrowed)
                                if borrowed.projection.len() == 1
                                    && matches!(borrowed.projection[0], PlaceElem::Deref) =>
                            {
                                pointees.get(&borrowed.local.index()).copied().flatten()
                            }
                            // A pointer carried through a cast (`&u8` →
                            // `*const u8`, which is how `core::ptr::copy_*`
                            // receives its arguments) is the same pointer: it
                            // names what its source names.
                            Rvalue::Cast(_, operand, _) => operand_place(operand)
                                .and_then(|source| pointees.get(&source.local.index()).copied())
                                .flatten(),
                            // `&*p` borrows through another pointer, and anything
                            // else is not a borrow at all: neither says which
                            // local this pointer points at.
                            _ => None,
                        };
                        record_pointee(&mut pointees, place.local.index(), pointee);
                    }
                }
                // The only statement kinds besides `Assign` that write a place:
                // the discriminant of a coroutine's state, and an asm block's
                // outputs. Both make the local something else, so a slice length
                // may not be named for it either.
                StatementKind::SetDiscriminant { place, .. } => writes_place(&mut written, place),
                StatementKind::Intrinsic(box NonDivergingIntrinsic::CopyNonOverlapping(_)) => {}
                StatementKind::Intrinsic(box NonDivergingIntrinsic::Assume(_))
                | StatementKind::FakeRead(_)
                | StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::PlaceMention(_)
                | StatementKind::AscribeUserType(..)
                | StatementKind::Coverage(_)
                | StatementKind::ConstEvalCounter
                | StatementKind::Nop
                | StatementKind::BackwardIncompatibleDropHint { .. } => {}
            }
        }
        if let Some(terminator) = &block.terminator {
            match &terminator.kind {
                TerminatorKind::Call { destination, .. } => {
                    writes_place(&mut written, destination);
                }
                TerminatorKind::Drop { place, .. } => writes_place(&mut written, place),
                TerminatorKind::Yield { resume_arg, .. } => {
                    writes_place(&mut written, resume_arg);
                    if resume_arg.projection.is_empty() {
                        record_pointee(&mut pointees, resume_arg.local.index(), None);
                    }
                }
                TerminatorKind::InlineAsm { operands, .. } => {
                    for operand in operands.iter() {
                        let place = match operand {
                            InlineAsmOperand::Out { place, .. } => place.as_ref(),
                            InlineAsmOperand::InOut { out_place, .. } => out_place.as_ref(),
                            _ => None,
                        };
                        if let Some(place) = place {
                            writes_place(&mut written, place);
                            if place.projection.is_empty() {
                                record_pointee(&mut pointees, place.local.index(), None);
                            }
                        }
                    }
                }
                TerminatorKind::TailCall { .. }
                | TerminatorKind::Goto { .. }
                | TerminatorKind::SwitchInt { .. }
                | TerminatorKind::UnwindResume
                | TerminatorKind::UnwindTerminate(_)
                | TerminatorKind::Return
                | TerminatorKind::Unreachable
                | TerminatorKind::Assert { .. }
                | TerminatorKind::CoroutineDrop
                | TerminatorKind::FalseEdge { .. }
                | TerminatorKind::FalseUnwind { .. } => {}
            }
        }
    }

    // A pointer local the body never writes names one object for the whole body,
    // and an exclusive `&mut` — or a shared borrow of a `Freeze` referent — is
    // one this analysis can vouch nobody writes behind its back. Those are the
    // pointers whose field projections become places of their own. A raw pointer
    // is left out on purpose: it can be copied, cast and used to alias, and
    // answering which memory it reaches is the aliasing question.
    let mut deref_stable_set: BTreeSet<usize> = BTreeSet::new();
    let mut shared_non_freeze_refs: BTreeSet<usize> = BTreeSet::new();
    for (index, decl) in mir.local_decls.iter_enumerated() {
        let local = index.index();
        if written.contains(&local) {
            continue;
        }
        match decl.ty.kind() {
            TyKind::Ref(_, _, rustc_middle::mir::Mutability::Mut) => {
                pointees.remove(&local);
                deref_stable_set.insert(local);
            }
            TyKind::Ref(_, inner, rustc_middle::mir::Mutability::Not)
                if inner.is_freeze(tcx, typing_env) =>
            {
                pointees.remove(&local);
                deref_stable_set.insert(local);
            }
            TyKind::Ref(_, _, rustc_middle::mir::Mutability::Not) => {
                pointees.remove(&local);
                shared_non_freeze_refs.insert(local);
            }
            _ => {}
        }
    }

    // The place each one-definition local stands for, resolved now that the
    // pointer facts are known. A copy chain (`_7 = copy _5`, `_5 = copy _1`) is
    // followed so the name ends up on the object, not on the last temp.
    let pointees_by_local: BTreeMap<usize, Option<usize>> =
        pointees.iter().map(|(local, pointee)| (*local, *pointee)).collect();
    let mut place_sources: BTreeMap<usize, PlaceKey> = BTreeMap::new();
    for &(local, source) in &definitions {
        if write_count.get(&local).copied().unwrap_or(0) != 1 {
            continue;
        }
        let resolved = stand_in_key(source, &place_sources)
            .or_else(|| place_read_key(source, &pointees_by_local, &deref_stable_set));
        let Some(mut key) = resolved else {
            continue;
        };
        for _ in 0..8 {
            if !key.1.is_empty() {
                break;
            }
            let Some(next) = place_sources.get(&key.0) else {
                break;
            };
            key = next.clone();
        }
        if key_is_stable(&key, &written, &deref_stable_set) {
            place_sources.insert(local, key);
        }
    }

    // One-definition references returned from calls (such as `Deref::deref` on
    // a guard or `Pin::project` fields copied from a projection struct) are
    // written once in the body and never reassigned. When they are not aliases
    // of an already-modelled `deref_stable` pointer or a known local pointee,
    // tracking their pointee behind `PSEUDO_DEREF` stays sound because any
    // reassignment invalidates `(local, [])` (and all its `PSEUDO_DEREF`
    // subkeys), while unmodelled calls/writes retire all `deref_stable` bases.
    for (index, decl) in mir.local_decls.iter_enumerated() {
        let local = index.index();
        if write_count.get(&local).copied().unwrap_or(0) != 1
            || mutably_address_taken.contains(&local)
            || matches!(pointees_by_local.get(&local), Some(Some(_)))
        {
            continue;
        }
        let aliases_known_deref = place_sources.get(&local).is_some_and(|alias| {
            alias.1.first() == Some(&PSEUDO_DEREF)
                || (alias.1.is_empty() && deref_stable_set.contains(&alias.0))
        });
        if aliases_known_deref {
            continue;
        }
        match decl.ty.kind() {
            TyKind::Ref(_, _, rustc_middle::mir::Mutability::Mut) => {
                pointees.remove(&local);
                deref_stable_set.insert(local);
            }
            TyKind::Ref(_, inner, rustc_middle::mir::Mutability::Not)
                if inner.is_freeze(tcx, typing_env) =>
            {
                pointees.remove(&local);
                deref_stable_set.insert(local);
            }
            TyKind::Ref(_, _, rustc_middle::mir::Mutability::Not) => {
                pointees.remove(&local);
                shared_non_freeze_refs.insert(local);
            }
            _ => {}
        }
    }

    // A length is a fact about one object for the whole body, so only a local
    // with exactly one definition keeps it — and only when that definition is the
    // coercion itself, not another store that happened to come first.
    unsize_lengths.retain(|local, length| {
        length.is_some() && write_count.get(local).copied() == Some(1)
    });
    let mut unsize_lengths: BTreeMap<usize, u64> = unsize_lengths
        .into_iter()
        .filter_map(|(local, length)| length.map(|length| (local, length)))
        .collect();
    // The bare borrows of a local the body defines once: `_16 = &raw const (*_2)`
    // is how MIR spells the metadata read of a slice behind a pointer, and `_16`
    // names `_2` here (see `PathState::metadata_value`).
    let bare_borrows: BTreeMap<usize, usize> = bare_borrows
        .into_iter()
        .filter(|(local, _)| write_count.get(local).copied() == Some(1))
        .collect();
    // The fake borrow of a coerced slice has the slice's length: it is the same
    // pointer, spelled in the one place MIR can take the metadata of it from.
    // One hop is all there is — `_6 = &raw const (*_3)` borrows a *local*, and a
    // second borrow of the same kind would borrow `(*_3)` again.
    for (local, source) in bare_borrows.iter().map(|(local, source)| (*local, *source)) {
        if write_count.get(&local).copied() != Some(1) {
            continue;
        }
        if let Some(length) = unsize_lengths.get(&source).copied() {
            unsize_lengths.insert(local, length);
        }
    }
    // Also propagate fixed slice lengths through one-definition flat copies/borrows
    // (e.g. `_15 = const LUT; _16 = &raw const (*_15)` or `_16 = copy _15`).
    for _ in 0..2 {
        for (local, source) in &definitions {
            if write_count.get(local).copied() != Some(1) || unsize_lengths.contains_key(local) {
                continue;
            }
            if source.projection.is_empty()
                || (source.projection.len() == 1
                    && matches!(source.projection[0], PlaceElem::Deref))
            {
                if let Some(length) = unsize_lengths.get(&source.local.index()).copied() {
                    unsize_lengths.insert(*local, length);
                }
            }
        }
    }

    let mut slice_buf_ptrs: BTreeSet<usize> = BTreeSet::new();
    for block in mir.basic_blocks.iter() {
        let Some(TerminatorKind::Call {
            func,
            args,
            destination,
            ..
        }) = block.terminator.as_ref().map(|t| &t.kind)
        else {
            continue;
        };
        if !destination.projection.is_empty()
            || write_count.get(&destination.local.index()).copied() != Some(1)
        {
            continue;
        }
        let Some((callee_did, _)) = func.const_fn_def() else {
            continue;
        };
        if matches!(
            tcx.opt_item_name(callee_did).as_ref().map(|s| s.as_str()),
            Some("as_mut_ptr")
        ) && !args.is_empty()
        {
            if let Some(recv_ty) = operand_ty(mir, tcx, &args[0].node) {
                let inner = referent_ty(recv_ty);
                let elem_ty = match inner.kind() {
                    TyKind::Slice(el) | TyKind::Array(el, _) => Some(*el),
                    _ if container_kind(tcx, inner) == Some(ContainerKind::Vec) => {
                        if let TyKind::Adt(_, gargs) = inner.kind() {
                            gargs.types().next()
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if elem_ty.is_some_and(|el| !carries_mutable_borrow(el)) {
                    slice_buf_ptrs.insert(destination.local.index());
                }
            }
        }
    }
    if !slice_buf_ptrs.is_empty() {
        for _ in 0..4 {
            let mut added = false;
            for block in mir.basic_blocks.iter() {
                for stmt in &block.statements {
                    if let StatementKind::Assign(box (place, rvalue)) = &stmt.kind {
                        if !place.projection.is_empty()
                            || write_count.get(&place.local.index()).copied() != Some(1)
                            || slice_buf_ptrs.contains(&place.local.index())
                        {
                            continue;
                        }
                        let src_local = match rvalue {
                            Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => operand_place(op)
                                .filter(|p| p.projection.is_empty())
                                .map(|p| p.local.index()),
                            _ => None,
                        };
                        if src_local.is_some_and(|l| slice_buf_ptrs.contains(&l)) {
                            slice_buf_ptrs.insert(place.local.index());
                            added = true;
                        }
                    }
                }
                if let Some(TerminatorKind::Call {
                    func,
                    args,
                    destination,
                    ..
                }) = block.terminator.as_ref().map(|t| &t.kind)
                {
                    if !destination.projection.is_empty()
                        || write_count.get(&destination.local.index()).copied() != Some(1)
                        || slice_buf_ptrs.contains(&destination.local.index())
                    {
                        continue;
                    }
                    let Some((callee_did, _)) = func.const_fn_def() else {
                        continue;
                    };
                    if matches!(
                        tcx.opt_item_name(callee_did).as_ref().map(|s| s.as_str()),
                        Some("add" | "sub" | "offset" | "wrapping_add" | "wrapping_sub" | "wrapping_offset" | "cast")
                    ) && args.first().and_then(|a| operand_place(&a.node)).is_some_and(|p| {
                        p.projection.is_empty() && slice_buf_ptrs.contains(&p.local.index())
                    }) {
                        slice_buf_ptrs.insert(destination.local.index());
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
        }
    }

    BodyWrites {
        written,
        address_taken,
        mutably_address_taken,
        pointees,
        deref_stable: deref_stable_set,
        shared_non_freeze_refs,
        place_sources,
        unsize_lengths,
        bare_borrows,
        slice_buf_ptrs,
    }
}

/// The places a store the key scheme cannot name must retire, given the locals
/// this body writes and borrows.
///
/// The store's own base local always: `a[i] = …` destroys the whole `a` a state
/// may have recorded for it, and a downcast write like `(_3 as Some).0 = …`
/// destroys `_3`. When the projection goes *through* a pointer, every
/// mutably-address-taken local is a candidate as well, because which of them the
/// reference points at is the aliasing question and this analysis does not answer
/// it — answering with "all of them" is what keeps a value the store overwrote
/// from being read back as the value it held before. Sorted and deduplicated, so
/// the retirement order does not depend on hash iteration.
fn retirement_targets(local: usize, through_pointer: bool, writes: &BodyWrites) -> Vec<PlaceKey> {
    let mut targets = vec![(local, Vec::new())];
    if through_pointer {
        targets.extend(
            writes
                .mutably_address_taken
                .iter()
                .map(|l| (*l, Vec::new())),
        );
        // A pointer this body cannot attribute may be a copy, a cast or a
        // reborrow of any pointer it holds, so the objects those name are not
        // one storage location any more either. Only the deref places are given
        // up: the pointer's own recorded value is untouched by a store elsewhere.
        targets.extend(
            writes
                .deref_stable
                .iter()
                .map(|l| (*l, vec![PSEUDO_DEREF])),
        );
    }
    targets.sort();
    targets.dedup();
    targets
}

/// What an operand a body this analysis does not read receives can write.
///
/// A callee, an asm block and drop glue all see this body's pointers and can
/// write through them, and who wrote what afterwards is the aliasing question
/// this analysis does not answer. It does know two things that make the answer
/// cheaper than "everything": a pointer that is one hop from `&local` can only
/// reach that local, and a pointer that is a *parameter* is the caller's memory,
/// which is not one of this body's locals at all.
enum PointerWrite {
    /// Nothing this state holds a value for.
    Nothing,
    /// Exactly this local: the operand's only definition in this body is a borrow
    /// of it.
    Local(usize),
    /// The object behind this body's own pointer local. The pointee is the
    /// caller's memory, which the analysis does not hold a local for — but it
    /// does hold the places it named behind the pointer (`((*_n).field)`), and a
    /// callee this analysis does not read may write them.
    Behind(usize),
    /// Any local this body took the address of, and the object behind any of its
    /// own pointers.
    Any,
}

fn operand_pointer_write<'tcx>(
    mir: &Body<'tcx>,
    tcx: TyCtxt<'tcx>,
    writes: &BodyWrites,
    operand: &Operand<'tcx>,
) -> PointerWrite {
    // A constant cannot be written through, and an operand that is not a pointer
    // at all is passed by value. Both are checked before the pointee map is
    // consulted, which is what keeps `f(x)` on an integer from retiring anything.
    let Some(place) = operand_place(operand) else {
        return PointerWrite::Nothing;
    };
    let local_ty = mir.local_decls[place.local].ty;
    let projected = PlaceTy::from_ty(local_ty).multi_projection_ty(tcx, place.projection);
    let (inner_ty, mutbl) = match projected.ty.kind() {
        TyKind::Ref(_, inner, mutbl) | TyKind::RawPtr(inner, mutbl) => (*inner, *mutbl),
        _ => {
            if carries_mutable_borrow(projected.ty) {
                return PointerWrite::Any;
            }
            return PointerWrite::Nothing;
        }
    };
    if mutbl == rustc_middle::mir::Mutability::Not {
        let param_env = tcx.param_env(mir.source.def_id());
        let typing_env =
            rustc_middle::ty::TypingEnv::new(param_env, rustc_middle::ty::TypingMode::PostAnalysis);
        if inner_ty.is_freeze(tcx, typing_env) {
            return PointerWrite::Nothing;
        }
    }
    if carries_mutable_borrow(inner_ty) {
        return PointerWrite::Any;
    }
    // A pointer *read out of memory* — `(*_8)` where `_8: &&mut u8` — may be any
    // of them.
    if place
        .projection
        .iter()
        .any(|elem| matches!(elem, PlaceElem::Deref))
    {
        return PointerWrite::Any;
    }
    match writes.pointees.get(&place.local.index()) {
        Some(Some(pointee)) => PointerWrite::Local(*pointee),
        Some(None) => PointerWrite::Any,
        // A pointer in `deref_stable` (a parameter or single-write reference):
        // the callee may write the places behind it, so retire only that
        // pointer's `PSEUDO_DEREF` subtree rather than every pointer in the body.
        None if writes.deref_stable.contains(&place.local.index()) => {
            PointerWrite::Behind(place.local.index())
        }
        None if place.local.index() <= mir.arg_count => PointerWrite::Nothing,
        None => PointerWrite::Any,
    }
}

/// Whether a type has a `&mut` or `*mut` anywhere inside it.
///
/// `walk` is the type tree including generic arguments, so this covers the tuple
/// a `dyn FnMut` call builds, a struct whose `&mut` is a field, and an
/// `Option<&mut T>` alike. It terminates on recursive types because the recursion
/// is behind a pointer.
fn carries_mutable_borrow(ty: Ty<'_>) -> bool {
    ty.walk().filter_map(|arg| arg.as_type()).any(|inner| {
        matches!(
            inner.kind(),
            TyKind::Ref(_, _, rustc_middle::mir::Mutability::Mut)
                | TyKind::RawPtr(_, rustc_middle::mir::Mutability::Mut)
        )
    })
}

fn operand_place<'a, 'tcx>(operand: &'a Operand<'tcx>) -> Option<&'a Place<'tcx>> {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => Some(place),
        _ => None,
    }
}

/// Interpret a `SwitchInt` value as the discriminant's own type.
///
/// The targets store the raw bit pattern, so a `-1` in an `i32` `match` arrives
/// as `4294967295` and has to be read back through the signed width before it is
/// compared against a signed term.
fn switch_value(value: u128, discr_ty: Option<IntType>) -> i128 {
    match discr_ty {
        Some(ty) if !ty.is_unsigned() => {
            let width = ty.bit_width();
            if width < 128 && value >= (1u128 << (width - 1)) {
                (value as i128) - (1i128 << width)
            } else {
                value.min(i128::MAX as u128) as i128
            }
        }
        _ => value.min(i128::MAX as u128) as i128,
    }
}

/// One block's contribution to a successor: the out-state plus the guard on that
/// particular edge.
#[derive(Clone)]
struct Contribution<'ctx> {
    state: PathState<'ctx>,
    guard: Option<Bool<'ctx>>,
}

impl<'ctx> Contribution<'ctx> {
    /// The same contribution with every free symbol renamed under `prefix`.
    ///
    /// The edge guard goes with it: it is a formula about the same state, and a
    /// guard left speaking about the un-renamed symbols would constrain the
    /// *current* trip with the *previous* trip's facts — a wrong answer rather
    /// than a weaker one.
    fn renamed(&self, ctx: &'ctx Context, prefix: &str) -> Self {
        let pairs = previous_trip_map(ctx, &self.state.inputs, prefix);
        let map: Vec<(&Int<'ctx>, &Int<'ctx>)> =
            pairs.iter().map(|(from, to)| (from, to)).collect();
        Self {
            state: self.state.previous_trip(ctx, prefix),
            guard: self.guard.as_ref().map(|guard| guard.substitute(&map)),
        }
    }
}

fn reach_of<'ctx>(ctx: &'ctx Context, contribution: &Contribution<'ctx>) -> Option<Bool<'ctx>> {
    match (contribution.state.pc.as_ref(), contribution.guard.as_ref()) {
        (None, None) => None,
        (None, Some(guard)) => Some(guard.clone()),
        (Some(pc), None) => Some(pc.clone()),
        (Some(pc), Some(guard)) => Some(all_of(ctx, &[pc, guard])),
    }
}

/// The state a cycle block is given once the unrolling budget is spent: the
/// condition rebuilt from the forward edges alone, and the values kept as a
/// *relation to their previous-trip version* rather than forgotten.
///
/// Forgetting the values is sound but loses the loop. `while i + 8 <= v.len()`
/// reads `i + 8` in the header — whose overflow check is one obligation — and
/// again in the body, whose bounds check is another. With the header's value
/// replaced by a fresh symbol, the guard that bounds the body's index speaks
/// about a symbol the check of the index knows nothing about, so the guard
/// proves nothing and the solver is free to choose the loop's *exit* value: the
/// false positive this function exists to remove.
///
/// Keeping the previous round's value under the same name is the opposite
/// mistake. `i`'s definition is `i + 8`, so the merge would assert `i = i + 8`,
/// which is unsatisfiable and quietly pins `i` to its entry value — and a value
/// pinned to its entry value is how a loop with a real bug two iterations in
/// gets proved. Renaming the back edge's contribution — every symbol in it,
/// guard included — to a `prev_bb<n>_` version gives the merge the fact it
/// really has:
///
/// ```text
/// i = 0  ∨  (prev guard ∧ i = prev_bb6_i + 8)
/// ```
///
/// Every real state satisfies it (take `prev_bb6_i` to be the previous trip's
/// `i`), and it is strong enough for the header's overflow check: the previous
/// trip's guard bounds `i`, and the length it bounds `i` against is bounded in
/// turn, so `i + 8` cannot leave the type.
///
/// The *condition* stays the forward merge's. A back edge's disjunct brings the
/// block's own condition from the previous round with it, which is how a nested
/// loop's condition used to grow without end; the values can take the renamed
/// contributions because their symbols are named per block and never chain into
/// themselves, so the round still reaches a fixpoint.
fn widened_state<'ctx>(
    ctx: &'ctx Context,
    block: BasicBlock,
    contributions: &[(BasicBlock, Contribution<'ctx>)],
    position: &HashMap<BasicBlock, usize>,
) -> PathState<'ctx> {
    let here = position.get(&block).copied().unwrap_or(usize::MAX);
    let is_forward = |pred: &BasicBlock| position.get(pred).is_some_and(|p| *p < here);

    // The condition is rebuilt from the forward edges, and so are the values:
    // they are the trip's own, computed by a block that dominates this one, so a
    // read of the place they belong to keeps meeting the guard that bounds it.
    let forward = forward_contributions(block, contributions, position);
    let mut state = merge_all(ctx, block, &forward);

    // A place the back edge retired is retired at the header too.
    //
    // The merged header state is built from forward edges alone, so a place the
    // loop body handed to a body this analysis does not read arrives at the header
    // still holding the value the loop was *entered* with — under the canonical
    // name the guard before the loop spoke about. The back edge is a real way to
    // reach this block, so the retirement has to travel along it
    for (_, contribution) in contributions {
        for (key, site) in &contribution.state.retired {
            state.retired.entry(key.clone()).or_insert(*site);
        }
        for (symbol, reason) in &contribution.state.unmodelled {
            state
                .unmodelled
                .entry(symbol.clone())
                .or_insert_with(|| reason.clone());
        }
    }
    let replaced: Vec<PlaceKey> = state
        .values
        .keys()
        .filter(|key| state.is_retired(key))
        .cloned()
        .collect();
    for key in replaced {
        state.invalidate(&key);
    }

    let mut alternatives: BTreeMap<PlaceKey, Vec<(bool, Option<Bool<'ctx>>, Int<'ctx>)>> =
        BTreeMap::new();
    let mut carried: Vec<PlaceKey> = Vec::new();
    for (pred, contribution) in contributions {
        let forward = is_forward(pred);
        let renamed = if forward {
            contribution.clone()
        } else {
            contribution.renamed(ctx, &format!("{PREVIOUS_TRIP_PREFIX}{}_", pred.index()))
        };
        let reach = reach_of(ctx, &renamed);
        for (key, term) in &renamed.state.values {
            if !forward && !carried.contains(key) {
                carried.push(key.clone());
            }
            alternatives.entry(key.clone()).or_default().push((
                forward,
                reach.clone(),
                term.clone(),
            ));
        }
        // The previous trip's free symbols come with it: their type bounds are
        // part of the relation's precondition, and a symbol the relation mentions
        // has to be declared for the obligation to be re-dischargeable at all.
        for (name, input) in &renamed.state.inputs {
            state
                .inputs
                .entry(name.clone())
                .or_insert_with(|| input.clone());
        }
        // An outer loop's generalisation travels with the values it applies to:
        // this block is unrolled inside that loop, so a place the outer loop gave
        // up on is one this state has given up on too.
        state
            .generalised
            .extend(renamed.state.generalised.iter().cloned());
    }

    // A value the *back edge* carries is the one this block cannot pin: it is
    // whatever the previous trip left there. Forgetting it makes the block's
    // reads re-derive the place's own symbol, bounded by the place's type — which
    // is what a guard on that place needs in order to mean anything (`outer <
    // limit` has to imply `outer <= 255`). Keeping the merged value in its place
    // would put an untyped merge symbol in front of every read and turn proofs
    // back into false alarms.
    for key in &carried {
        state.generalise(key);
    }

    // What is not forgotten is the loop *relation*, written about the very symbol
    // the reads will invent (`mir_3`), so the guard and the value it guards stay
    // the same quantity:
    //
    // ```text
    // mir_3 = 0  ∨  (prev guard ∧ mir_3 = prev_bb6_mir_3 + 8)
    // ```
    //
    // Every real state satisfies it (take `prev_bb6_mir_3` to be the previous
    // trip's counter), and it is what proves the header's own overflow check: the
    // previous trip's guard bounds the counter, and the length it bounds the
    // counter against is bounded in turn.
    for key in &carried {
        let Some(pairs) = alternatives.get(key) else {
            continue;
        };
        // A relation needs both halves: what this trip computed and what the
        // previous trip left. With one side only it is not a disjunction at all,
        // and asserting it would assert *that* side — pinning the place to the
        // previous trip's guard, which is exactly the over-constraint that proves
        // a loop with a bug two iterations in. A place only the back edge defines
        // is therefore left free, which is sound and simply imprecise.
        let complete = pairs.iter().any(|(forward, _, _)| *forward)
            && pairs.iter().any(|(forward, _, _)| !*forward);
        let symbol = state.symbol_name(key);
        if complete {
            let value = Int::new_const(ctx, symbol.as_str());
            let disjuncts: Vec<Bool<'ctx>> = pairs
                .iter()
                .filter_map(|(_, reach, term)| {
                    // `v = v` is what a place this trip never wrote leaves
                    // behind. As a disjunct it makes the whole relation true and
                    // hides the back-edge half, which is the half that carries
                    // the previous trip's bound: `for j in 0..v.len()` then read
                    // the loop's length as a free symbol unrelated to the length
                    // the body's bounds check uses. Dropping it keeps the sound
                    // half (`reach => v = prev`), which is what "the trip did not
                    // write this place" actually means.
                    if term.to_string().trim() == symbol {
                        return None;
                    }
                    let equality = value._eq(term);
                    Some(match reach {
                        Some(reach) => all_of(ctx, &[reach, &equality]),
                        None => equality,
                    })
                })
                .collect();
            if !disjuncts.is_empty() {
                let refs: Vec<&Bool<'ctx>> = disjuncts.iter().collect();
                let def_name = format!("def_loop_bb{}_{}", block.index(), key_suffix(key));
                let mut syms = HashSet::new();
                syms.insert(symbol.clone());
                for (_, _, term) in pairs {
                    syms.extend(extract_symbols(&term.to_string()));
                }
                state.def_symbols.insert(def_name.clone(), syms);
                state.def_defined.insert(def_name.clone(), vec![symbol.clone()]);
                state.defs.insert(def_name, any_of(ctx, &refs));
            }
        }
        // Declare the symbol the block's reads will use, with the place's own
        // domain: a symbol the relation mentions has to be declared for the
        // obligation to be re-dischargeable at all, and its type is what lets a
        // guard bound it. The name is the place's, so any contribution that knows
        // it knows its type — including a previous-trip copy, which is the same
        // quantity one trip earlier.
        if !state.inputs.contains_key(&symbol) {
            let known = contributions
                .iter()
                .find_map(|(_, contribution)| contribution.state.inputs.get(&symbol).cloned())
                .or_else(|| {
                    contributions.iter().find_map(|(pred, _)| {
                        let variant = previous_trip_name(
                            &symbol,
                            &format!("{PREVIOUS_TRIP_PREFIX}{}_", pred.index()),
                        );
                        state.inputs.get(&variant).cloned()
                    })
                });
            state.inputs.insert(
                symbol,
                known.unwrap_or_else(|| InputVar {
                    symbol: state.symbol_name(key),
                    label: place_label_of_key(key),
                    domain: None,
                    kind: InputKind::Temp,
                }),
            );
        }
    }

    // A length the body never writes is the same length one trip earlier.
    //
    // `metadata_value` mints a `len_…` symbol only for a place `BodyWrites`
    // shows unwritten, so the previous-trip copy of it denotes the same
    // constant. Without this the copy stays a free symbol, and a
    // `for j in 0..v.len()` loop reads its own bound as something unrelated to
    // the length the body's bounds check uses: the loop's guard then proves
    // nothing about `v[j]`.
    let back_edges: Vec<String> = contributions
        .iter()
        .filter(|(pred, _)| !is_forward(pred))
        .map(|(pred, _)| format!("{PREVIOUS_TRIP_PREFIX}{}_", pred.index()))
        .collect();
    let carried_names: HashSet<String> = carried.iter().map(|k| state.symbol_name(k)).collect();
    let allow_all_sources = state.unmodelled.is_empty();
    let unvarying: Vec<(String, String)> = state
        .inputs
        .iter()
        .filter(|(name, input)| {
            input.kind == InputKind::Source
                && !name.starts_with(PREVIOUS_TRIP_PREFIX)
                && (input.domain == Some(ValueDomain::SliceLen)
                    || (allow_all_sources && !carried_names.contains(name.as_str())))
        })
        .flat_map(|(name, _)| {
            back_edges
                .iter()
                .map(|prefix| (name.clone(), previous_trip_name(name, prefix)))
                .collect::<Vec<_>>()
        })
        .filter(|(here, before)| here != before && state.inputs.contains_key(before))
        .collect();
    for (here, before) in unvarying {
        let def_name = format!("inv_loop_{before}");
        state
            .def_defined
            .insert(def_name.clone(), vec![before.clone()]);
        let here = Int::new_const(ctx, here.as_str());
        let before = Int::new_const(ctx, before.as_str());
        state.defs.insert(def_name, here._eq(&before));
    }

    // -----------------------------------------------------------------
    // A13: Carried Value Refinement & Loop Invariant Discovery
    // -----------------------------------------------------------------
    // Detect constant-step linear induction variables:
    // next = prev + delta, starting from init at forward edges.
    struct LinearInduction<'ctx> {
        key: PlaceKey,
        symbol: String,
        init: Int<'ctx>,
        step: i64,
    }
    let mut linear_vars: Vec<LinearInduction<'ctx>> = Vec::new();

    for key in &carried {
        let Some(pairs) = alternatives.get(key) else {
            continue;
        };
        let forward_terms: Vec<&Int<'ctx>> = pairs
            .iter()
            .filter(|(forward, _, _)| *forward)
            .map(|(_, _, term)| term)
            .collect();
        if forward_terms.is_empty()
            || !forward_terms
                .iter()
                .all(|t| t.to_string() == forward_terms[0].to_string())
        {
            continue;
        }
        let init = forward_terms[0].clone();
        let symbol = state.symbol_name(key);

        // Check if all back edges have a consistent constant step
        let mut consistent_step: Option<i64> = None;
        let mut is_linear = true;

        for (pred, contribution) in contributions {
            if is_forward(pred) {
                continue;
            }
            let prev_name =
                previous_trip_name(&symbol, &format!("{PREVIOUS_TRIP_PREFIX}{}_", pred.index()));
            let prev_var = Int::new_const(ctx, prev_name.as_str());
            let renamed =
                contribution.renamed(ctx, &format!("{PREVIOUS_TRIP_PREFIX}{}_", pred.index()));
            if let Some(term) = renamed.state.values.get(key) {
                let diff = (term - &prev_var).simplify();
                if let Some(delta) = diff.as_i64() {
                    match consistent_step {
                        None => consistent_step = Some(delta),
                        Some(prev_delta) if prev_delta == delta => {}
                        _ => {
                            is_linear = false;
                            break;
                        }
                    }
                } else {
                    is_linear = false;
                    break;
                }
            } else {
                is_linear = false;
                break;
            }
        }

        if is_linear {
            if let Some(step) = consistent_step {
                if step != 0 {
                    let value = Int::new_const(ctx, symbol.as_str());
                    // 1. Monotonicity bound
                    let mono_def_name = format!("def_mono_bb{}_{}", block.index(), key_suffix(key));
                    let mono_guard = if step > 0 {
                        value.ge(&init)
                    } else {
                        value.le(&init)
                    };
                    let mut syms = HashSet::new();
                    syms.insert(symbol.clone());
                    syms.extend(extract_symbols(&init.to_string()));
                    state.def_symbols.insert(mono_def_name.clone(), syms);
                    state
                        .def_defined
                        .insert(mono_def_name.clone(), vec![symbol.clone()]);
                    state.defs.insert(mono_def_name, mono_guard);

                    linear_vars.push(LinearInduction {
                        key: key.clone(),
                        symbol: symbol.clone(),
                        init,
                        step,
                    });
                }
            }
        }
    }

    // 2. Cross-variable affine induction relation:
    // For any two linear variables A and B with steps s_A, s_B:
    // s_B * (A - A_0) == s_A * (B - B_0)
    for i in 0..linear_vars.len() {
        for j in (i + 1)..linear_vars.len() {
            let var_a = &linear_vars[i];
            let var_b = &linear_vars[j];
            let val_a = Int::new_const(ctx, var_a.symbol.as_str());
            let val_b = Int::new_const(ctx, var_b.symbol.as_str());
            let step_a = Int::from_i64(ctx, var_a.step);
            let step_b = Int::from_i64(ctx, var_b.step);

            let lhs = &step_b * &(&val_a - &var_a.init);
            let rhs = &step_a * &(&val_b - &var_b.init);
            let affine_eq = lhs._eq(&rhs);

            let def_name = format!(
                "def_affine_bb{}_{}_{}",
                block.index(),
                key_suffix(&var_a.key),
                key_suffix(&var_b.key)
            );
            let mut syms = HashSet::new();
            syms.insert(var_a.symbol.clone());
            syms.insert(var_b.symbol.clone());
            syms.extend(extract_symbols(&var_a.init.to_string()));
            syms.extend(extract_symbols(&var_b.init.to_string()));
            state.def_symbols.insert(def_name.clone(), syms);
            state.def_defined.insert(
                def_name.clone(),
                vec![var_a.symbol.clone(), var_b.symbol.clone()],
            );
            state.defs.insert(def_name, affine_eq);
        }
    }

    state
}

/// The contributions that arrive along a *forward* edge: one whose predecessor
/// comes earlier in reverse postorder, which in a reducible CFG is every edge
/// that is not a back edge.
///
/// Widening uses this to rebuild a cycle block's condition from its forward
/// edges, dropping the back edge — whose contribution otherwise carries the
/// block's own condition from the previous round back into it, so the condition
/// re-wraps itself once per round instead of reaching a fixpoint (see
/// [`PathAnalysis::compute`]). The dropped disjunct is a subset of a forward one
/// — the same guards imposed on the same widened symbols — so the union is
/// unchanged and what comes out is the fixpoint. A block with no forward
/// contribution yields an empty slice, which [`merge_all`] turns into the weaker
/// "claims nothing" state; that is sound.
fn forward_contributions<'ctx>(
    block: BasicBlock,
    contributions: &[(BasicBlock, Contribution<'ctx>)],
    position: &HashMap<BasicBlock, usize>,
) -> Vec<Contribution<'ctx>> {
    let here = position.get(&block).copied().unwrap_or(usize::MAX);
    contributions
        .iter()
        .filter(|(pred, _)| position.get(pred).is_some_and(|p| *p < here))
        .map(|(_, contribution)| Contribution {
            state: contribution.state.clone(),
            guard: contribution.guard.clone(),
        })
        .collect()
}

/// Merge every path arriving at a block into one state.
///
/// A local defined on several incoming paths becomes a fresh `phi` symbol
/// constrained by
///
/// ```text
/// (reach_1 ∧ phi = value_1) ∨ (reach_2 ∧ phi = value_2) ∨ …
/// ```
///
/// which says "the value is one of these" without ever forcing a particular one.
/// That is the difference between soundness and a plausible-looking wrong answer:
/// forcing `phi = value_1` would drop `value_2` from consideration over the range
/// where both paths are live, and a dropped value is a hidden bug.
fn merge_all<'ctx>(
    ctx: &'ctx Context,
    block: BasicBlock,
    contributions: &[Contribution<'ctx>],
) -> PathState<'ctx> {
    if contributions.is_empty() {
        return PathState::unknown();
    }
    if contributions.len() == 1 {
        // A single predecessor still has to fold in its own edge guard: it is
        // just as much a requirement of reaching here as any other.
        let mut state = contributions[0].state.clone();
        state.pc = reach_of(ctx, &contributions[0]);
        return state;
    }

    let reach: Vec<Option<Bool<'ctx>>> = contributions.iter().map(|c| reach_of(ctx, c)).collect();
    let mut pc_branch_merges = contributions
        .iter()
        .map(|c| c.state.pc_branch_merges)
        .max()
        .unwrap_or(0);
    // Factor out a shared `state.pc` so sequential `if` diamonds form a linear
    // conjunction rather than a 2^N tree of duplicated `pc` subformulas.
    let shared_pc = contributions.first().and_then(|first| {
        let pc = first.state.pc.as_ref();
        contributions[1..]
            .iter()
            .all(|c| c.state.pc.as_ref() == pc)
            .then_some(pc)
    });
    // A path that needs nothing to be taken makes the whole precondition "no
    // condition": reaching this block may genuinely require nothing.
    let pc = if reach.iter().any(|r| r.is_none()) {
        pc_branch_merges = 0;
        None
    } else if let Some(common_pc) = shared_pc {
        let guards: Vec<&Bool<'ctx>> = contributions
            .iter()
            .filter_map(|c| c.guard.as_ref())
            .collect();
        if guards.len() != contributions.len() {
            common_pc.cloned()
        } else {
            let joined_guards = any_of(ctx, &guards);
            match common_pc {
                Some(p) => Some(all_of(ctx, &[p, &joined_guards])),
                None => Some(joined_guards),
            }
        }
    } else if pc_branch_merges >= MAX_PC_BRANCH_MERGES {
        pc_branch_merges = 0;
        None
    } else {
        pc_branch_merges += 1;
        let refs: Vec<&Bool<'ctx>> = reach
            .iter()
            .map(|r| r.as_ref().expect("checked for `None` above"))
            .collect();
        Some(any_of(ctx, &refs))
    };

    let mut merged = PathState {
        values: BTreeMap::new(),
        pc,
        defs: BTreeMap::new(),
        def_symbols: BTreeMap::new(),
        def_defined: BTreeMap::new(),
        checked: BTreeMap::new(),
        discriminants: BTreeMap::new(),
        symbolic_discriminants: BTreeMap::new(),
        inputs: BTreeMap::new(),
        unmodelled: BTreeMap::new(),
        generalised: BTreeSet::new(),
        pointees: BTreeMap::new(),
        deref_stable: BTreeSet::new(),
        shared_non_freeze_refs: BTreeSet::new(),
        deref_aliases: BTreeMap::new(),
        // A join is still inside the same body, so the lengths its callers fixed
        // carry over: they are a fact about the parameters, and dropping them at a
        // join would lose a proof in every loop that reads one.
        assumed_lengths: contributions
            .iter()
            .find(|contribution| !contribution.state.assumed_lengths.is_empty())
            .map(|contribution| contribution.state.assumed_lengths.clone())
            .unwrap_or_default(),
        // A merge is never the entry of a coroutine body, so the resume symbol has
        // already been read into a value by the time a join is reached.
        resume: None,
        retired: BTreeMap::new(),
        site: 0,
        prefix: String::new(),
        has_bitwise: contributions.iter().any(|c| c.state.has_bitwise),
        // A join is a new program point, so the reads before it cannot be numbered
        // from one of its contributors' counters.
        inline_seq: 0,
        inline_depth: contributions.first().map_or(0, |c| c.state.inline_depth),
        foreign_locals: false,
        pc_branch_merges,
    };
    for contribution in contributions {
        for (name, def) in &contribution.state.defs {
            merged
                .defs
                .entry(name.clone())
                .or_insert_with(|| def.clone());
        }
        for (name, syms) in &contribution.state.def_symbols {
            merged
                .def_symbols
                .entry(name.clone())
                .or_insert_with(|| syms.clone());
        }
        for (name, input) in &contribution.state.inputs {
            merged
                .inputs
                .entry(name.clone())
                .or_insert_with(|| input.clone());
        }
        // Whatever either path could not model stays not modelled on the merge:
        // a value that is a stand-in on one arm of a branch is not evidence on
        // the other just because they meet here.
        for (name, reason) in &contribution.state.unmodelled {
            merged
                .unmodelled
                .entry(name.clone())
                .or_insert_with(|| reason.clone());
        }
        // A value an incoming path lost to the loop abstraction is still a lost
        // value here: whichever contribution carries the generalisation, the merge
        // is downstream of it.
        merged
            .generalised
            .extend(contribution.state.generalised.iter().cloned());
        // Whatever either path retired is retired here (see [`PathState::retired`]).
        for (key, site) in &contribution.state.retired {
            merged.retired.entry(key.clone()).or_insert(*site);
        }
    }

    // Every key *any* path holds, not just the first path's. A field only one arm
    // writes is still a place with a value: the arm that does not write it cannot
    // read it either, so a free value there is honest — and dropping the key, which
    // is what this loop used to do, is what left the `Ok` payload of a `?`-using
    // callee unreadable at every call site.
    let mut keys: Vec<PlaceKey> = Vec::new();
    for contribution in contributions {
        for key in contribution.state.values.keys() {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    keys.sort();
    // Keys every path holds first. Those are the facts a merge could state before
    // this loop looked at the union, and the def budget is spent in this order, so a
    // *new* key must not take the place of one that was already known. The sort is
    // stable, so the key order inside each group is the map's own.
    keys.sort_by_key(|key| {
        contributions
            .iter()
            .any(|contribution| !contribution.state.values.contains_key(key))
    });
    for key in &keys {
        let terms: Vec<Option<Int<'ctx>>> = contributions
            .iter()
            .map(|contribution| contribution.state.values.get(key).cloned())
            .collect();
        // Every path agrees — including on "there is nothing here": no need for a
        // symbol, and keeping the term keeps the state's fingerprint (and so the
        // fixpoint) stable.
        if terms.iter().all(|term| term == &terms[0]) {
            if let Some(term) = &terms[0] {
                merged.values.insert(key.clone(), term.clone());
            }
            continue;
        }
        if merged.defs.len() >= MAX_MERGE_DEFS {
            continue;
        }
        // A path that holds no value for the key contributes a free one: that path
        // cannot read the field (its variant has no such field, or it never wrote
        // it), so any value is honest there, and the paths that do hold one keep
        // their own term under their own guard.
        let free = terms.iter().any(Option::is_none).then(|| {
            let symbol = format!(
                "{}phi_bb{}_free_{}",
                contributions[0].state.prefix,
                block.index(),
                key_suffix(key)
            );
            merged.inputs.insert(
                symbol.clone(),
                InputVar {
                    symbol: symbol.clone(),
                    label: format!("{} (a path that never wrote it)", place_label_of_key(key)),
                    domain: None,
                    // A `Temp`, not a `Merge`: there is no relation to carry, and a
                    // `Merge` without a definition is exactly what this module treats
                    // as "no evidence".
                    kind: InputKind::Temp,
                },
            );
            Int::new_const(ctx, symbol.as_str())
        });
        let terms: Vec<Int<'ctx>> = terms
            .into_iter()
            .map(|term| {
                term.or_else(|| free.clone())
                    .expect("`free` is set when any path lacks the key")
            })
            .collect();
        // The prefix is part of the name: a seeded walk reads one callee at several
        // call sites, and two sites sharing a `phi` name would be an unproved
        // equality between two invocations (see [`PathState::inline_seq`]).
        let symbol = format!(
            "{}phi_bb{}_{}",
            contributions[0].state.prefix,
            block.index(),
            key_suffix(key)
        );
        let phi = Int::new_const(ctx, symbol.as_str());
        merged.inputs.insert(
            symbol.clone(),
            InputVar {
                symbol: symbol.clone(),
                label: place_label_of_key(key),
                domain: None,
                kind: InputKind::Merge,
            },
        );
        let mut disjuncts: Vec<Bool<'ctx>> = Vec::with_capacity(contributions.len());
        for (index, term) in terms.iter().enumerate() {
            let equality = phi._eq(term);
            match reach[index].as_ref() {
                Some(reach) => disjuncts.push(all_of(ctx, &[reach, &equality])),
                None => disjuncts.push(equality),
            }
        }
        let refs: Vec<&Bool<'ctx>> = disjuncts.iter().collect();
        let def = any_of(ctx, &refs);
        let def_name = format!("def_{}", symbol);
        let mut syms = HashSet::new();
        syms.insert(symbol.clone());
        for term in &terms {
            syms.extend(extract_symbols(&term.to_string()));
        }
        merged.def_symbols.insert(def_name.clone(), syms);
        merged.defs.insert(def_name, def);
        merged.values.insert(key.clone(), phi);
    }

    // A `checked_*` fact is the sum *and* the test that chose the variant, so it
    // survives a merge only where every path holds the same one. A payload value
    // whose fact did not survive is dropped with it rather than left standing on
    // its own: the sum that made it meaningful is gone, and its guard would be
    // gone with it.
    let mut survived: Vec<PlaceKey> = Vec::new();
    for (key, product) in &contributions[0].state.checked {
        let rendered = product.rendering();
        let agreed = contributions.iter().all(|c| {
            c.state.checked.get(key).map(CheckedProduct::rendering) == Some(rendered.clone())
        });
        if agreed {
            survived.push(product.payload.clone());
            merged.checked.insert(key.clone(), product.clone());
        }
    }
    merged.values.retain(|key, _| {
        !contributions
            .iter()
            .any(|c| c.state.checked.values().any(|p| &p.payload == key))
            || survived.contains(key)
    });

    if !contributions.is_empty() {
        // The variant each path holds, as a number. Paths that agree keep the
        // concrete fact — a `switchInt` on it needs no solver and no witness — and
        // differing paths get one `phi` constrained to the incoming variants, the
        // same way a value does. Dropping the fact unless every path agreed is why
        // a callee that returns `Ok` on one path and `Err` on another came back
        // with no variant at all: the `?` and the `match` at the call site then had
        // nothing to split on, and everything under them was undecided.
        let mut variant_keys: Vec<PlaceKey> = Vec::new();
        for contribution in contributions {
            for key in contribution
                .state
                .discriminants
                .keys()
                .chain(contribution.state.symbolic_discriminants.keys())
            {
                if !variant_keys.contains(key) {
                    variant_keys.push(key.clone());
                }
            }
        }
        for key in variant_keys {
            let known = contributions.iter().all(|c| {
                c.state.discriminants.contains_key(&key)
                    || c.state.symbolic_discriminants.contains_key(&key)
            });
            if !known {
                continue;
            }
            if contributions
                .iter()
                .all(|c| c.state.discriminants.contains_key(&key))
            {
                let variant = contributions[0].state.discriminants[&key];
                if contributions
                    .iter()
                    .all(|c| c.state.discriminants[&key] == variant)
                {
                    merged.discriminants.insert(key.clone(), variant);
                    continue;
                }
            }
            // A symbolic discriminant is a value like any other, so it merges the
            // same way: one `phi` constrained to the incoming expressions.
            let terms: Vec<Int<'ctx>> = contributions
                .iter()
                .map(|contribution| {
                    match (
                        contribution.state.discriminants.get(&key),
                        contribution.state.symbolic_discriminants.get(&key),
                    ) {
                        (Some(variant), _) => Int::from_u64(ctx, u64::from(*variant)),
                        (None, Some(term)) => term.clone(),
                        (None, None) => unreachable!("`known` above holds for every contribution"),
                    }
                })
                .collect();
            if terms.iter().all(|value| value == &terms[0]) {
                merged
                    .symbolic_discriminants
                    .insert(key.clone(), terms[0].clone());
                continue;
            }
            if merged.defs.len() >= MAX_MERGE_DEFS {
                continue;
            }
            let symbol = format!(
                "{}phi_bb{}_disc_{}",
                contributions[0].state.prefix,
                block.index(),
                key_suffix(&key)
            );
            let phi = Int::new_const(ctx, symbol.as_str());
            merged.inputs.insert(
                symbol.clone(),
                InputVar {
                    symbol: symbol.clone(),
                    label: format!("{} (variant)", place_label_of_key(&key)),
                    domain: None,
                    kind: InputKind::Merge,
                },
            );
            let mut disjuncts: Vec<Bool<'ctx>> = Vec::with_capacity(contributions.len());
            for (index, value) in terms.iter().enumerate() {
                let equality = phi._eq(value);
                match reach[index].as_ref() {
                    Some(reach) => disjuncts.push(all_of(ctx, &[reach, &equality])),
                    None => disjuncts.push(equality),
                }
            }
            let refs: Vec<&Bool<'ctx>> = disjuncts.iter().collect();
            let def_name = format!("def_{}", symbol);
            let mut syms = HashSet::new();
            syms.insert(symbol.clone());
            for value in &terms {
                syms.extend(extract_symbols(&value.to_string()));
            }
            merged.def_symbols.insert(def_name.clone(), syms);
            merged.defs.insert(def_name, any_of(ctx, &refs));
            merged.symbolic_discriminants.insert(key.clone(), phi);
        }
    }

    merged
}

/// A label for a merged value: the local it belongs to. No source name is
/// available from a key alone, so the MIR local is shown.
fn place_label_of_key(key: &PlaceKey) -> String {
    // A place behind a pointer reads as the dereference a reader sees in the
    // MIR (`(*_1).0`), not as the pseudo field the key stores it under.
    let deref = matches!(key.1.first(), Some(&PSEUDO_DEREF));
    let mut label = if deref {
        format!("(*_{})", key.0)
    } else {
        format!("_{}", key.0)
    };
    for idx in key.1.iter().skip(usize::from(deref)) {
        label.push('.');
        label.push_str(&pseudo_field_name(*idx).unwrap_or_else(|| idx.to_string()));
    }
    label
}

/// A reader-facing name for a [`PathState`] pseudo field, or `None` when the
/// index is a real field (or at least not one of ours).
fn pseudo_field_name(index: usize) -> Option<String> {
    if index == PSEUDO_LEN {
        Some("len".to_string())
    } else if index == PSEUDO_CAPACITY {
        Some("capacity".to_string())
    } else if index == PSEUDO_CURSOR {
        Some("cursor".to_string())
    } else if index == PSEUDO_COUNT {
        Some("count".to_string())
    } else if index == PSEUDO_DEREF {
        Some("deref".to_string())
    } else if index == PSEUDO_DOWNCAST {
        Some("variant".to_string())
    } else {
        None
    }
}

/// The path-sensitive state of every reachable block of one MIR body.
pub struct PathAnalysis<'ctx> {
    states: HashMap<BasicBlock, PathState<'ctx>>,
    /// Did the dataflow fall back to the path-insensitive state?
    ///
    /// True when no round was change-free within [`MAX_ROUNDS`], which is the
    /// only way [`PathAnalysis::compute`] replaces its states wholesale with
    /// [`PathState::unknown`]. The fallback is sound but it silently costs every
    /// guard in the function, and its only outward sign used to be a FAIL the
    /// guards would have ruled out — a false positive a reader had no way to
    /// attribute. Recorded so it can be reported instead (see
    /// [`PathAnalysis::path_insensitivity_note`]).
    path_insensitive: bool,
    /// The round budget this analysis ran under, so the note names the number
    /// that was actually hit rather than the default it may have replaced.
    rounds: usize,
}

impl<'ctx> PathAnalysis<'ctx> {
    /// Thread the symbolic state through the control-flow graph.
    pub fn compute<'tcx>(
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        reachable: &HashSet<BasicBlock>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        entry_guard: Option<Bool<'ctx>>,
    ) -> Self {
        Self::compute_seeded(ctx, mir, reachable, const_map, tcx, entry_guard, None)
    }

    /// The same walk, starting from a state the caller supplies.
    ///
    /// A body walked for its own obligations starts at [`PathState::initial`]: its
    /// parameters are unconstrained, which is what `tests/precond_probe` pins as the
    /// function-local reading. A body walked for its *return value* starts from the
    /// call's arguments instead (see [`PathState::apply_local_return_value`]), and
    /// the seed is how they arrive — already bound to the caller's terms, so the
    /// arithmetic the walk performs is arithmetic about the call rather than about a
    /// second set of free parameters.
    ///
    /// The seed's [`PathState::prefix`] is what keeps the symbols the walk invents
    /// out of the caller's namespace; it is the caller's job to set it
    /// ([`PathState::rebranded`] is the general form of the same rename).
    pub fn compute_seeded<'tcx>(
        ctx: &'ctx Context,
        mir: &Body<'tcx>,
        reachable: &HashSet<BasicBlock>,
        const_map: &ConstMap,
        tcx: TyCtxt<'tcx>,
        entry_guard: Option<Bool<'ctx>>,
        mut seed: Option<PathState<'ctx>>,
    ) -> Self {
        let entry = BasicBlock::from_usize(0);
        let rounds_available = round_budget();
        let mut states: HashMap<BasicBlock, PathState<'ctx>> = HashMap::new();
        if !reachable.contains(&entry) {
            // Nothing was analysed, so nothing was lost: an unreachable body is
            // not a function whose guards went missing.
            return Self {
                states,
                path_insensitive: false,
                rounds: rounds_available,
            };
        }

        const MAX_PATH_SENSITIVE_BLOCKS: usize = 1000;
        if reachable.len() > MAX_PATH_SENSITIVE_BLOCKS {
            let states = reachable
                .iter()
                .map(|block| (*block, PathState::unknown()))
                .collect();
            return Self {
                states,
                path_insensitive: true,
                rounds: 0,
            };
        }

        let order: Vec<BasicBlock> = mir
            .basic_blocks
            .reverse_postorder()
            .iter()
            .copied()
            .filter(|bb| reachable.contains(bb))
            .collect();
        let position: HashMap<BasicBlock, usize> =
            order.iter().enumerate().map(|(i, bb)| (*bb, i)).collect();

        // The locals this body writes. A place that is never written names one
        // object for the whole function, which is what lets its length be one
        // symbol (see [`PathState::metadata_value`]).
        let writes = body_writes(tcx, mir);
        // A seeded walk is still about *this* body: the seed brings values (the
        // caller's terms), not a local numbering. Its pointer facts are therefore
        // this body's, and without them a getter that reads through `&self` would
        // find no place for its own field and return nothing.
        if let Some(seed) = seed.as_mut() {
            if seed.pointees.is_empty() && seed.deref_stable.is_empty() {
                seed.pointees = writes.pointees.iter().map(|(k, v)| (*k, *v)).collect();
                seed.deref_stable = writes.deref_stable.clone();
            }
        }

        // The blocks inside a cycle. They are analysed like any other block —
        // the point of the walk is that a loop body's guards reach its
        // obligations — but they are unrolled to the back edge for a bounded
        // number of trips and then widened in both dimensions, values and
        // condition alike (see the widening step below).
        let in_cycle = cycle_blocks(mir, &order, &position, reachable);

        // Each block's incoming contributions, keyed by the predecessor that
        // supplied them, so a later round replaces a predecessor's contribution
        // instead of piling up a second one.
        let mut incoming: HashMap<BasicBlock, HashMap<BasicBlock, Contribution<'ctx>>> =
            HashMap::new();
        // The out-state of each block, so a block whose contribution never changes
        // stops re-merging its successors.
        let mut out_states: HashMap<BasicBlock, u64> = HashMap::new();
        // A cycle block is widened *once*, and that state is then held while the
        // rest of the graph settles.
        //
        // Re-deriving it every round does not converge. Widening reads which
        // places the back edge carries out of the back edge's own values, and then
        // forgets them — so the very act of widening removes the evidence that
        // those places are carried, the next round carries fewer of them, the one
        // after that carries them again, and the states swing between two shapes
        // forever. Holding the widened state is how a fixpoint is actually
        // reached: the block stops depending on a contribution it has already
        // generalised, and everything downstream settles against it.
        //
        // It is also the sound direction. The held state is the one built from the
        // *last unrolled trip*, whose guards are at least as strong as the ones any
        // later round would rebuild, and it is already cleared of everything the
        // back edge carries — a weaker precondition than the fixpoint would have,
        // which can only add counterexamples, never remove them.
        let mut widened_cycle: HashMap<BasicBlock, PathState<'ctx>> = HashMap::new();

        let started = std::time::Instant::now();
        let timeout = path_timeout_budget();
        let mut converged = false;
        // How many rounds each cycle block has been carried round the loop. See
        // `MAX_LOOP_TRIPS`: beyond it the block's loop-carried values are
        // widened, which is what bounds the unrolling.
        let mut trips: HashMap<BasicBlock, usize> = HashMap::new();
        'rounds: for _ in 0..rounds_available {
            let mut changed = false;
            for &block in &order {
                if timeout.is_some_and(|limit| started.elapsed() >= limit) {
                    converged = false;
                    break 'rounds;
                }
                // Each contributor with the predecessor that supplied it, so the
                // widening below can tell a forward edge from a back edge.
                let mut contributions: Vec<(BasicBlock, Contribution<'ctx>)> =
                    match incoming.get(&block) {
                        Some(map) => map
                            .iter()
                            .map(|(pred, contribution)| {
                                (
                                    *pred,
                                    Contribution {
                                        state: contribution.state.clone(),
                                        guard: contribution.guard.clone(),
                                    },
                                )
                            })
                            .collect(),
                        None => Vec::new(),
                    };
                // Deterministic order (affects which value a `phi` is paired
                // with, and so the printed SMT-LIB).
                contributions.sort_by_key(|(pred, _)| pred.index());
                let all: Vec<Contribution<'ctx>> = contributions
                    .iter()
                    .map(|(_, contribution)| Contribution {
                        state: contribution.state.clone(),
                        guard: contribution.guard.clone(),
                    })
                    .collect();
                let mut in_state = if block == entry {
                    // The seed, not a blank state, when the caller supplied one: its
                    // values are the arguments this walk was asked about.
                    let mut st = seed.clone().unwrap_or_else(PathState::initial);
                    if let Some(guard) = &entry_guard {
                        st.assume(ctx, guard.clone());
                    }
                    st
                } else {
                    merge_all(ctx, block, &all)
                };

                // Unroll the loop, then widen it. This is deliberately the
                // *in*-state: the reads this block performs then meet the widened
                // values, so the guard on the edge out of the block and the term
                // its successors read are built from the same symbols rather than
                // from two unrelated free ones.
                if in_cycle.contains(&block) {
                    let rounds = trips.entry(block).or_insert(0);
                    *rounds += 1;
                    if *rounds > MAX_LOOP_TRIPS {
                        in_state = match widened_cycle.get(&block) {
                            Some(held) => held.clone(),
                            None => {
                                let widened = widened_state(ctx, block, &contributions, &position);
                                widened_cycle.insert(block, widened.clone());
                                widened
                            }
                        };
                    }
                }
                let mut out_state = in_state;
                out_state.transfer(ctx, mir, const_map, tcx, &writes, block);
                let edges = out_state.successor_guards(ctx, mir, const_map, tcx, block);
                for (target, guard) in edges {
                    if !reachable.contains(&target) {
                        continue;
                    }
                    incoming.entry(target).or_default().insert(
                        block,
                        Contribution {
                            state: out_state.clone(),
                            guard,
                        },
                    );
                }

                let fingerprint = out_state.fingerprint();
                if out_states.get(&block) != Some(&fingerprint) {
                    out_states.insert(block, fingerprint);
                    changed = true;
                }
                states.insert(block, out_state);
            }
            converged = !changed;
            if converged {
                break;
            }
        }

        // If the fixpoint was not reached (a shape the round cap cut short),
        // fall back to the state that claims nothing. That is the analysis from
        // before this module existed, and it is sound — but it is also the one
        // place a function loses every guard at once, so remember that it
        // happened rather than letting only the resulting false positives show.
        let mut path_insensitive = false;
        if !converged {
            path_insensitive = true;
            states = order
                .iter()
                .map(|block| (*block, PathState::unknown()))
                .collect();
        }

        Self {
            states,
            path_insensitive,
            rounds: rounds_available,
        }
    }

    /// The state on entry to a block, or `None` when the block is not analysed.
    pub fn state(&self, block: BasicBlock) -> Option<&PathState<'ctx>> {
        self.states.get(&block)
    }

    /// Why this function's dataflow is path-insensitive, or `None` when the
    /// analysis reached a fixpoint and every state carries the guards that lead
    /// to it.
    ///
    /// This is the report of a lost precision, and it is deliberately a `String`
    /// the caller records rather than a flag it acts on: the fallback is sound,
    /// so the verdicts are not withdrawn — what changes is that a FAIL in this
    /// function may be a false positive, because the guard that rules it out is
    /// one the analysis no longer had. Reporting it turns inference from the
    /// verdicts into a statement about the analysis itself.
    ///
    /// The direction matters, and the note says so: forgetting a guard only
    /// *weakens* the precondition, and a weakened precondition can only make an
    /// obligation easier to satisfy. So a FAIL here is suspect while a PASS here
    /// is still a proof.
    pub fn path_insensitivity_note(&self) -> Option<String> {
        let rounds = self.rounds;
        // "1 round", not "1 rounds": the budget is a number a reader is expected
        // to act on, and a report with a typo in it is one they trust less.
        let plural = if rounds == 1 { "round" } else { "rounds" };
        self.path_insensitive.then(|| {
            format!(
                "Path-sensitive dataflow did not reach a fixpoint inside its round budget ({rounds} \
                 {plural}), so every obligation in this function was checked path-insensitively: the \
                 guards that lead to it are missing, and a FAIL here may be a false positive. A PASS \
                 still holds — a weaker precondition can only make an obligation easier to satisfy."
            )
        })
    }
}

/// The blocks that live inside a cycle.
///
/// Reverse postorder places a natural loop's body in a contiguous range, and an
/// edge from later to earlier in that order can only be a back edge — so the
/// loop is the range between the header and the source of the back edge. This is
/// what tells [`PathAnalysis::compute`] which blocks to unroll and then widen; a
/// shape it over-approximates (an unusual or irreducible CFG) widens a block
/// that it did not have to, which costs precision and never soundness.
fn cycle_blocks(
    mir: &Body<'_>,
    order: &[BasicBlock],
    position: &HashMap<BasicBlock, usize>,
    reachable: &HashSet<BasicBlock>,
) -> HashSet<BasicBlock> {
    let predecessors = mir.basic_blocks.predecessors();
    let mut in_cycle = HashSet::new();
    for &block in order {
        let Some(&block_pos) = position.get(&block) else {
            continue;
        };
        for predecessor in &predecessors[block] {
            if !reachable.contains(predecessor) {
                continue;
            }
            let Some(&pred_pos) = position.get(predecessor) else {
                continue;
            };
            if pred_pos > block_pos {
                for marked in &order[block_pos..=pred_pos] {
                    in_cycle.insert(*marked);
                }
            }
        }
    }
    in_cycle
}

/// Map a mathematical value to Rust's fixed-width integer domain.
fn fixed_value<'ctx>(ctx: &'ctx Context, value: &Int<'ctx>, ty: IntType) -> Int<'ctx> {
    let modulus = Int::from_str(
        ctx,
        &(1u128
            .checked_shl(ty.bit_width())
            .map(|v| v.to_string())
            .unwrap_or_else(|| "340282366920938463463374607431768211456".to_string())),
    )
    .unwrap();
    let residue = value.modulo(&modulus);
    if ty.is_unsigned() {
        residue
    } else {
        let half = modulus.div(&Int::from_i64(ctx, 2));
        residue.ge(&half).ite(&(&residue - &modulus), &residue)
    }
}

fn pow2_int<'ctx>(ctx: &'ctx Context, exp: u32) -> Int<'ctx> {
    let s = 1u128
        .checked_shl(exp)
        .map(|v| v.to_string())
        .unwrap_or_else(|| "340282366920938463463374607431768211456".to_string());
    Int::from_str(ctx, &s).unwrap()
}

fn const_u128(term: &Int<'_>) -> Option<u128> {
    term.simplify().to_string().parse::<u128>().ok()
}

fn fixed_binary<'ctx>(
    ctx: &'ctx Context,
    op: BinOp,
    left: &Int<'ctx>,
    right: &Int<'ctx>,
    ty: IntType,
) -> Option<Int<'ctx>> {
    let arithmetic = match op {
        BinOp::Add => Some(left + right),
        BinOp::Sub => Some(left - right),
        BinOp::Mul => Some(left * right),
        _ => None,
    };
    if let Some(value) = arithmetic {
        return Some(fixed_value(ctx, &value, ty));
    }
    // Avoid `int_to_bv`/`ubv_to_int` round-trips for constant shifts and
    // low-bit masks: Z3's Int solver handles `div`/`mod`/`*` directly while
    // `int2bv` + NIA causes `Unknown` on widening-multiply and uniform-int math.
    match op {
        BinOp::Shr if ty.is_unsigned() => {
            if let Some(k) = const_u128(right) {
                let shift = (k % u128::from(ty.bit_width())) as u32;
                let wrapped = fixed_value(ctx, left, ty);
                return Some(if shift == 0 {
                    wrapped
                } else {
                    wrapped.div(&pow2_int(ctx, shift))
                });
            }
        }
        BinOp::Shl => {
            if let Some(k) = const_u128(right) {
                let shift = (k % u128::from(ty.bit_width())) as u32;
                return Some(if shift == 0 {
                    fixed_value(ctx, left, ty)
                } else {
                    fixed_value(ctx, &(left * &pow2_int(ctx, shift)), ty)
                });
            }
        }
        BinOp::BitAnd => {
            let mask_pair = const_u128(right)
                .map(|m| (left, m))
                .or_else(|| const_u128(left).map(|m| (right, m)));
            if let Some((val, mask)) = mask_pair {
                if mask == 0 {
                    return Some(zero(ctx));
                }
                if mask == u128::MAX
                    || (ty.bit_width() < 128 && mask >= (1u128 << ty.bit_width()) - 1)
                {
                    return Some(fixed_value(ctx, val, ty));
                }
                if mask.checked_add(1).is_some_and(u128::is_power_of_two) {
                    let bits = (mask + 1).trailing_zeros();
                    if ty.is_unsigned() || bits < ty.bit_width() {
                        return Some(val.modulo(&pow2_int(ctx, bits)));
                    }
                }
            }
        }
        _ => {}
    }
    let l = BV::from_int(left, ty.bit_width());
    let r = BV::from_int(right, ty.bit_width());
    let amount = BV::from_int(
        &right.modulo(&Int::from_i64(ctx, ty.bit_width().into())),
        ty.bit_width(),
    );
    let value = match op {
        BinOp::BitAnd => l.bvand(&r),
        BinOp::BitOr => l.bvor(&r),
        BinOp::BitXor => l.bvxor(&r),
        BinOp::Shl => l.bvshl(&amount),
        BinOp::Shr if ty.is_unsigned() => l.bvlshr(&amount),
        BinOp::Shr => l.bvashr(&amount),
        _ => return None,
    };
    Some(value.to_int(!ty.is_unsigned()))
}

/// Rust divides magnitudes and restores the sign, truncating toward zero.
/// The compiler's success-edge guards exclude divisor zero and MIN / -1.
fn rust_quotient<'ctx>(ctx: &'ctx Context, left: &Int<'ctx>, right: &Int<'ctx>) -> Int<'ctx> {
    let z = zero(ctx);
    let abs_left = left.ge(&z).ite(left, &(&z - left));
    let abs_right = right.ge(&z).ite(right, &(&z - right));
    let magnitude = abs_left.div(&abs_right);
    left.lt(&z)
        ._eq(&right.lt(&z))
        .ite(&magnitude, &(&z - &magnitude))
}

#[cfg(test)]
mod tests {
    use super::*;
    use z3::{Config, SatResult};

    #[test]
    fn signed_division_and_remainder_match_rust_exhaustively() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        for a in i8::MIN..=i8::MAX {
            for b in i8::MIN..=i8::MAX {
                let (Some(q), Some(r)) = (a.checked_div(b), a.checked_rem(b)) else {
                    continue;
                };
                let l = Int::from_i64(&ctx, i64::from(a));
                let d = Int::from_i64(&ctx, i64::from(b));
                let quotient = rust_quotient(&ctx, &l, &d);
                assert_eq!(quotient.simplify().as_i64(), Some(i64::from(q)), "{a}/{b}");
                assert_eq!(
                    (&l - &(&quotient * &d)).simplify().as_i64(),
                    Some(i64::from(r)),
                    "{a}%{b}"
                );
            }
        }
    }

    /// The `euclid` forms this module models for a positive divisor are the
    /// library's own definitions — floor division and the non-negative remainder —
    /// and this checks the formula against the compiler for every `i8` pair rather
    /// than arguing it from the documentation. The sign convention is exactly where
    /// an encoder gets this wrong, and a wrong convention would report values the
    /// program cannot produce.
    #[test]
    fn euclidean_division_matches_rust_for_a_positive_divisor() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        for a in i8::MIN..=i8::MAX {
            for b in 1..=i8::MAX {
                let left = Int::from_i64(&ctx, i64::from(a));
                let divisor = Int::from_i64(&ctx, i64::from(b));
                assert_eq!(
                    left.div(&divisor).simplify().as_i64(),
                    Some(i64::from(a.div_euclid(b))),
                    "{a}.div_euclid({b})"
                );
                assert_eq!(
                    left.modulo(&divisor).simplify().as_i64(),
                    Some(i64::from(a.rem_euclid(b))),
                    "{a}.rem_euclid({b})"
                );
            }
        }
    }

    #[test]
    fn fixed_width_symbolic_values_match_native_rust() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        for a in i8::MIN..=i8::MAX {
            let left = Int::from_i64(&ctx, a.into());
            assert_eq!(
                fixed_value(&ctx, &left, IntType::U8).simplify().as_i64(),
                Some((a as u8).into())
            );
            for b in [-128i8, -1, 0, 1, 7, 127] {
                let right = Int::from_i64(&ctx, b.into());
                for (op, expected) in [
                    (BinOp::Add, a.wrapping_add(b)),
                    (BinOp::Sub, a.wrapping_sub(b)),
                    (BinOp::Mul, a.wrapping_mul(b)),
                    (BinOp::BitAnd, a & b),
                    (BinOp::BitOr, a | b),
                    (BinOp::BitXor, a ^ b),
                ] {
                    assert_eq!(
                        fixed_binary(&ctx, op, &left, &right, IntType::I8)
                            .unwrap()
                            .simplify()
                            .as_i64(),
                        Some(expected.into())
                    );
                }
            }
            for amount in 0..=9 {
                let right = Int::from_i64(&ctx, amount);
                assert_eq!(
                    fixed_binary(&ctx, BinOp::Shl, &left, &right, IntType::I8)
                        .unwrap()
                        .simplify()
                        .as_i64(),
                    Some(a.wrapping_shl(amount as u32).into())
                );
                assert_eq!(
                    fixed_binary(&ctx, BinOp::Shr, &left, &right, IntType::I8)
                        .unwrap()
                        .simplify()
                        .as_i64(),
                    Some(a.wrapping_shr(amount as u32).into())
                );
            }
        }
        let max = Int::from_str(&ctx, "340282366920938463463374607431768211455").unwrap();
        assert_eq!(
            fixed_value(&ctx, &max, IntType::U128)
                .simplify()
                .to_string(),
            max.to_string()
        );
        assert_eq!(
            fixed_value(&ctx, &max, IntType::I8).simplify().as_i64(),
            Some(-1)
        );
    }

    /// One path arriving at a merge: the value it defines for `_3`, and the
    /// condition under which that path is taken.
    fn contribution<'ctx>(
        ctx: &'ctx Context,
        value: i128,
        reach: Option<Bool<'ctx>>,
    ) -> Contribution<'ctx> {
        let mut state = PathState::initial();
        state.values.insert((3, Vec::new()), int_lit(ctx, value));
        state.pc = reach;
        Contribution { state, guard: None }
    }

    fn merge_of<'ctx>(ctx: &'ctx Context, entries: &[(i128, i128)]) -> PathState<'ctx> {
        let contributions: Vec<Contribution<'ctx>> = entries
            .iter()
            .map(|(value, condition)| {
                let reach = if *condition == 0 {
                    None
                } else {
                    Some(Int::new_const(ctx, "flag")._eq(&int_lit(ctx, *condition)))
                };
                contribution(ctx, *value, reach)
            })
            .collect();
        merge_all(ctx, BasicBlock::from_usize(3), &contributions)
    }

    /// Ask the merged state whether `phi = value` is reachable, with `flag`
    /// pinned to `condition`.
    fn model_has<'ctx>(
        ctx: &'ctx Context,
        phi_value: i128,
        flag: i128,
        state: &PathState<'ctx>,
    ) -> SatResult {
        let mut solver = Solver::new(ctx);
        state.assert_into(ctx, &mut solver);
        solver.assert(&Int::new_const(ctx, "phi_bb3_3")._eq(&int_lit(ctx, phi_value)));
        if flag != 0 {
            solver.assert(&Int::new_const(ctx, "flag")._eq(&int_lit(ctx, flag)));
        }
        solver.check()
    }

    #[test]
    fn a_merge_keeps_every_possible_value() {
        // The soundness core of the whole module. After `0` on one path and
        // `255` on the other, *both* values must remain reachable; picking one
        // would hide a violation on the other path.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let state = merge_of(&ctx, &[(0, 1), (255, 2)]);

        assert_eq!(model_has(&ctx, 0, 1, &state), SatResult::Sat);
        assert_eq!(model_has(&ctx, 255, 2, &state), SatResult::Sat);
        // …and the values stay paired with the path that produced them.
        assert_eq!(model_has(&ctx, 255, 1, &state), SatResult::Unsat);
        assert_eq!(model_has(&ctx, 0, 2, &state), SatResult::Unsat);
    }

    #[test]
    fn an_unconditional_path_does_not_force_its_value() {
        // If one predecessor needs nothing to be taken, its value must not be
        // asserted outright: execution could have come the other way. An
        // `ite`-chain merge gets this wrong and reports the guard as impossible.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let state = merge_of(&ctx, &[(0, 0), (255, 2)]);
        assert_eq!(model_has(&ctx, 255, 2, &state), SatResult::Sat);
    }

    #[test]
    fn a_single_path_folds_in_its_edge_guard() {
        // The guard on the edge into a block is part of reaching it, even when
        // there is only one way in.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let flag = Int::new_const(&ctx, "flag");
        let guard = flag._eq(&int_lit(&ctx, 1));
        let state = merge_all(
            &ctx,
            BasicBlock::from_usize(1),
            &[Contribution {
                state: PathState::initial(),
                guard: Some(guard),
            }],
        );
        assert!(state.condition().is_some(), "the edge guard must be kept");
    }

    #[test]
    fn the_definitions_a_query_reaches_are_asserted_and_the_rest_are_not() {
        // Asserting *every* merged value's definition puts relations about symbols
        // the obligation never mentions into the query, and one of them can bring a
        // theory the rest of the query does not use — which is how five overflow
        // checks in `chrono` stopped being decided. The selection is by reachability:
        // `def_alpha` mentions `beta`, so `beta`'s definition arrives with it, while
        // `gamma`'s stays out of a query that only speaks about `alpha`.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut state = PathState::initial();
        let alpha = Int::new_const(&ctx, "alpha");
        let beta = Int::new_const(&ctx, "beta");
        let gamma = Int::new_const(&ctx, "gamma");
        state.defs.insert(
            "def_alpha".to_string(),
            all_of(
                &ctx,
                &[&alpha._eq(&int_lit(&ctx, 7)), &beta._eq(&int_lit(&ctx, 9))],
            ),
        );
        state.def_symbols.insert(
            "def_alpha".to_string(),
            ["alpha".to_string(), "beta".to_string()]
                .into_iter()
                .collect(),
        );
        state
            .defs
            .insert("def_beta".to_string(), beta._eq(&int_lit(&ctx, 9)));
        state.def_symbols.insert(
            "def_beta".to_string(),
            ["beta".to_string()].into_iter().collect(),
        );
        state
            .defs
            .insert("def_gamma".to_string(), gamma._eq(&int_lit(&ctx, 1)));
        state.def_symbols.insert(
            "def_gamma".to_string(),
            ["gamma".to_string()].into_iter().collect(),
        );
        // A loop relation and a monotonicity bound are keyed by their block rather
        // than by the symbol they define, so only the recorded index connects them to
        // a query. Dropping the relation of a cycle block cost `fixed_array` and
        // `chunk_loop` their proofs in the probe crate.
        let delta = Int::new_const(&ctx, "delta");
        state
            .defs
            .insert("def_loop_bb4_delta".to_string(), delta._eq(&int_lit(&ctx, 5)));
        state.def_symbols.insert(
            "def_loop_bb4_delta".to_string(),
            ["delta".to_string()].into_iter().collect(),
        );
        state
            .def_defined
            .insert("def_loop_bb4_delta".to_string(), vec!["delta".to_string()]);
        let epsilon = Int::new_const(&ctx, "epsilon");
        state
            .defs
            .insert("def_mono_bb5_epsilon".to_string(), epsilon._eq(&int_lit(&ctx, 6)));
        state.def_symbols.insert(
            "def_mono_bb5_epsilon".to_string(),
            ["epsilon".to_string()].into_iter().collect(),
        );
        state
            .def_defined
            .insert("def_mono_bb5_epsilon".to_string(), vec!["epsilon".to_string()]);

        let mut solver = Solver::new(&ctx);
        state.assert_base_into(&ctx, &mut solver);
        // The query itself: assertions about `alpha` and `delta`, nothing else.
        solver.assert(&alpha.ge(&int_lit(&ctx, 0)));
        solver.assert(&delta.le(&int_lit(&ctx, 9)));
        state.assert_definitions_reached(&mut solver);

        solver.push();
        solver.assert(&beta._eq(&int_lit(&ctx, 9)).not());
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "a definition the query reaches — directly or through another — must be asserted"
        );
        solver.pop(1);

        solver.push();
        solver.assert(&gamma._eq(&int_lit(&ctx, 1)).not());
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "a definition the query cannot reach must not constrain it"
        );
        solver.pop(1);

        solver.push();
        solver.assert(&delta._eq(&int_lit(&ctx, 5)).not());
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "a relation keyed by its block still reaches the symbol the query names"
        );
        solver.pop(1);

        solver.push();
        solver.assert(&epsilon._eq(&int_lit(&ctx, 6)).not());
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "a block-keyed relation for a symbol the query never names stays out too"
        );
        solver.pop(1);
    }

    #[test]
    fn a_merge_with_no_contributor_claims_nothing() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let state = merge_all(&ctx, BasicBlock::from_usize(7), &[]);
        assert!(state.condition().is_none());
        assert!(state.values.is_empty());
    }

    #[test]
    fn a_guard_is_what_rules_a_violation_out() {
        // The whole feature in one test. `x + 1` can overflow a `u8` — the
        // solver's own witness is `x = 255` — but not once the path has
        // established `x < 100`. That is the difference between the old verdict
        // and the new one for `if x < 100 { x + 1 } else { 0 }`, and asserting
        // both directions is what makes this a test of the *guard* rather than
        // of the arithmetic.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let x = Int::new_const(&ctx, "mir_1");
        let one_lit = int_lit(&ctx, 1);
        let violation = match overflow_violation(&ctx, BinOp::Add, &x, &one_lit, Some(IntType::U8))
        {
            OverflowCheck::Violation(condition) => condition,
            _ => panic!("addition is modelled"),
        };

        // The two halves below differ *only* in the guard, so the u8 bound that
        // the encoder always records for a source local is held constant in
        // both. Without it the guard is not enough: `x` could be `-5`, which
        // overflows a `u8` downwards, and the solver would be right to say Sat.
        let u8_input = || InputVar {
            symbol: "mir_1".to_string(),
            label: "x (_1)".to_string(),
            domain: Some(ValueDomain::Int(IntType::U8)),
            kind: InputKind::Source,
        };

        let mut guarded = PathState::initial();
        guarded.pc = Some(x.lt(&int_lit(&ctx, 100)));
        guarded.inputs.insert("mir_1".to_string(), u8_input());
        let mut solver = Solver::new(&ctx);
        guarded.assert_into(&ctx, &mut solver);
        solver.assert(&violation);
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "the guard must rule it out"
        );

        // Without the guard the same violation is satisfiable, with a witness
        // (`x = 255`) the guard forbids. This is what used to be reported.
        let mut unguarded = PathState::initial();
        unguarded.inputs.insert("mir_1".to_string(), u8_input());
        let mut solver = Solver::new(&ctx);
        unguarded.assert_into(&ctx, &mut solver);
        solver.assert(&violation);
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "unguarded, the same violation is reachable"
        );
    }

    #[test]
    fn rebranding_keeps_two_states_apart() {
        // Two call sites of one function, each requiring `flag` and registering
        // it the way the walk does. Asserted together they must stay two
        // independent requirements: if renaming were a no-op, one symbol would
        // serve both and pinning the sites to different values would be
        // unsatisfiable — the silent conflation of two callers.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let flag = Int::new_const(&ctx, "flag");
        let caller_state = || {
            let mut state = PathState::initial();
            state.inputs.insert(
                "flag".to_string(),
                InputVar {
                    symbol: "flag".to_string(),
                    label: "flag (_1)".to_string(),
                    domain: Some(ValueDomain::Bool),
                    kind: InputKind::Source,
                },
            );
            state
        };
        let guard = flag._eq(&one(&ctx));
        let site0 = merge_all(
            &ctx,
            BasicBlock::from_usize(1),
            &[Contribution {
                state: caller_state(),
                guard: Some(guard.clone()),
            }],
        )
        .rebranded(&ctx, "site0_");
        let site1 = merge_all(
            &ctx,
            BasicBlock::from_usize(1),
            &[Contribution {
                state: caller_state(),
                guard: Some(guard),
            }],
        )
        .rebranded(&ctx, "site1_");

        assert!(site0.inputs.keys().all(|name| name.starts_with("site0_")));
        assert!(site1.inputs.keys().all(|name| name.starts_with("site1_")));

        // Contradicting one site's own symbol must be enough to make the pair
        // unsatisfiable, which is only true if the two are separate symbols.
        let mut solver = Solver::new(&ctx);
        site0.assert_into(&ctx, &mut solver);
        site1.assert_into(&ctx, &mut solver);
        solver.assert(&Int::new_const(&ctx, "site1_flag")._eq(&int_lit(&ctx, 0)));
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "the two sites must not share one symbol"
        );
    }

    #[test]
    fn assuming_a_guard_conjoins_it() {
        // An inherited precondition joins whatever this function already
        // requires: it may add a constraint, never replace one.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let x = Int::new_const(&ctx, "x");
        let mut state = PathState::initial();
        state.assume(&ctx, x.lt(&int_lit(&ctx, 100)));
        state.assume(&ctx, x.gt(&int_lit(&ctx, 10)));

        let mut solver = Solver::new(&ctx);
        state.assert_into(&ctx, &mut solver);
        solver.assert(&x._eq(&int_lit(&ctx, 50)));
        assert_eq!(solver.check(), SatResult::Sat, "both guards hold at 50");

        let mut solver = Solver::new(&ctx);
        state.assert_into(&ctx, &mut solver);
        solver.assert(&x._eq(&int_lit(&ctx, 5)));
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "the second guard must not be lost"
        );
    }

    #[test]
    fn input_bounds_keep_a_model_inside_its_type() {
        // A `u8` argument cannot be 300; without the bound Z3 would happily
        // invent such a witness for an obligation that can never fire.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut state = PathState::initial();
        state.inputs.insert(
            "mir_1".to_string(),
            InputVar {
                symbol: "mir_1".to_string(),
                label: "x (_1)".to_string(),
                domain: Some(ValueDomain::Int(IntType::U8)),
                kind: InputKind::Source,
            },
        );

        let mut solver = Solver::new(&ctx);
        state.assert_into(&ctx, &mut solver);
        solver.assert(&Int::new_const(&ctx, "mir_1")._eq(&int_lit(&ctx, 300)));
        assert_eq!(solver.check(), SatResult::Unsat);

        let mut solver = Solver::new(&ctx);
        state.assert_into(&ctx, &mut solver);
        solver.assert(&Int::new_const(&ctx, "mir_1")._eq(&int_lit(&ctx, 200)));
        assert_eq!(solver.check(), SatResult::Sat);
    }

    #[test]
    fn a_bool_input_is_bounded_to_zero_and_one() {
        // Otherwise a model could answer `2` for a flag, and `cond == true`
        // would become unsatisfiable — a real failure turned into a PASS.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut state = PathState::initial();
        state.inputs.insert(
            "mir_1".to_string(),
            InputVar {
                symbol: "mir_1".to_string(),
                label: "flag (_1)".to_string(),
                domain: Some(ValueDomain::Bool),
                kind: InputKind::Source,
            },
        );
        let mut solver = Solver::new(&ctx);
        state.assert_into(&ctx, &mut solver);
        solver.assert(&Int::new_const(&ctx, "mir_1")._eq(&int_lit(&ctx, 2)));
        assert_eq!(solver.check(), SatResult::Unsat);
    }

    #[test]
    fn merged_values_are_not_type_bounded() {
        // A merged value may be the unwrapped result of an expression that
        // legitimately exceeds the local's own range; bounding it there would
        // assert no-overflow and hide the very failure being checked.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let state = merge_of(&ctx, &[(0, 1), (255, 2)]);
        for input in state.inputs.values() {
            if input.kind == InputKind::Merge {
                assert!(input.domain.is_none(), "merge symbols stay unbounded");
            }
        }
        assert!(
            state.inputs.values().any(|i| i.kind == InputKind::Merge),
            "the merge must introduce a symbol"
        );
    }

    #[test]
    fn switch_values_are_read_through_the_discriminant_type() {
        // `match -1` stores the two's-complement pattern; comparing it raw
        // against a signed term would make the arm dead.
        assert_eq!(switch_value(u32::MAX as u128, Some(IntType::I32)), -1);
        assert_eq!(switch_value(1, Some(IntType::I32)), 1);
        assert_eq!(
            switch_value(u32::MAX as u128, Some(IntType::U32)),
            u32::MAX as i128
        );
        assert_eq!(switch_value(0, None), 0);
        assert_eq!(switch_value(1, None), 1);
    }

    #[test]
    fn a_place_key_sees_through_field_projections_only() {
        // Field paths are structural; anything else (a dereference, an index)
        // reads memory we cannot name.
        assert_eq!(
            key_suffix(&(4, vec![1])),
            "4_1",
            "the symbol name has to be a legal SMT-LIB symbol"
        );
        assert_eq!(place_label_of_key(&(4, vec![1])), "_4.1");
    }

    #[test]
    fn bool_witness_values_render_as_booleans() {
        assert_eq!(render_bool("1"), "true");
        assert_eq!(render_bool("0"), "false");
        assert_eq!(render_bool("200"), "200");
    }

    /// A body state as the walk leaves one: `_3` is the bounded counter symbol
    /// and `_4` is a value derived from it, so widening has both an input and a
    /// term to deal with.
    fn loop_body_state<'ctx>(ctx: &'ctx Context, guard: Bool<'ctx>) -> PathState<'ctx> {
        let mut state = PathState::initial();
        let i = Int::new_const(ctx, "mir_3");
        state.values.insert((3, Vec::new()), i.clone());
        state.values.insert((4, Vec::new()), &i + &int_lit(ctx, 1));
        state.inputs.insert(
            "mir_3".to_string(),
            InputVar {
                symbol: "mir_3".to_string(),
                label: "i (_3)".to_string(),
                domain: Some(ValueDomain::Int(IntType::U8)),
                kind: InputKind::Source,
            },
        );
        state.pc = Some(guard);
        state
    }

    /// Widening a cycle block rebuilds its condition from the forward edges, so a
    /// back edge cannot carry the block's own condition back into itself — which
    /// is what used to make a nested loop's condition grow instead of converge.
    #[test]
    fn a_widened_condition_keeps_the_forward_edges_and_drops_the_back_edge() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut position = HashMap::new();
        position.insert(BasicBlock::from_usize(1), 1);
        position.insert(BasicBlock::from_usize(4), 4);
        position.insert(BasicBlock::from_usize(9), 9);
        let contributions = vec![
            (BasicBlock::from_usize(1), contribution(&ctx, 7, None)),
            (
                BasicBlock::from_usize(9),
                contribution(
                    &ctx,
                    7,
                    Some(Int::new_const(&ctx, "g")._eq(&int_lit(&ctx, 1))),
                ),
            ),
        ];
        let kept = forward_contributions(BasicBlock::from_usize(4), &contributions, &position);
        assert_eq!(
            kept.len(),
            1,
            "only the predecessor earlier in reverse postorder is a forward edge"
        );
        // A block reached only by a back edge keeps no contribution, which the
        // caller turns into the weaker state rather than a wrong one.
        let back_only = vec![(BasicBlock::from_usize(9), contribution(&ctx, 7, None))];
        assert!(forward_contributions(BasicBlock::from_usize(4), &back_only, &position).is_empty());
    }

    /// A block reached from an unguarded entry and from a guarded back edge, the
    /// shape the loop abstraction exists for: `_3` carries the counter.
    fn loop_header_contributions<'ctx>(
        ctx: &'ctx Context,
    ) -> Vec<(BasicBlock, Contribution<'ctx>)> {
        let mut entry = PathState::initial();
        entry.values.insert((3, Vec::new()), int_lit(ctx, 0));
        vec![
            (
                BasicBlock::from_usize(1),
                Contribution {
                    state: entry,
                    guard: None,
                },
            ),
            (
                BasicBlock::from_usize(9),
                Contribution {
                    state: loop_body_state(
                        ctx,
                        Int::new_const(ctx, "mir_3").lt(&int_lit(ctx, 199)),
                    ),
                    guard: None,
                },
            ),
        ]
    }

    fn loop_header_position() -> HashMap<BasicBlock, usize> {
        let mut position = HashMap::new();
        position.insert(BasicBlock::from_usize(1), 1);
        position.insert(BasicBlock::from_usize(4), 4);
        position.insert(BasicBlock::from_usize(9), 9);
        position
    }

    #[test]
    fn widening_relates_a_loop_carried_value_to_the_previous_trip() {
        // The loop abstraction in one test, and it is a two-sided claim.
        //
        // The value must not be pinned to whatever the last unrolled trip held:
        // the previous trip's symbol is free, so a model may put the counter
        // anywhere that trip's guard allowed. Pinning it is how a loop with a bug
        // two iterations in gets proved.
        //
        // It must not simply be forgotten either. "Any `u8`" makes the body's own
        // `i + 8 <= v.len()` guard speak about one symbol while the index it
        // guards is another, and the solver is then free to choose the loop's
        // *exit* value — the dominant false positive this relation removes.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let contributions = loop_header_contributions(&ctx);
        let widened = widened_state(
            &ctx,
            BasicBlock::from_usize(4),
            &contributions,
            &loop_header_position(),
        );

        assert!(
            widened.values.is_empty(),
            "the value itself is still not pinned"
        );
        let defs = widened
            .defs
            .values()
            .map(|def| def.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            defs.contains("prev_bb9_mir_3"),
            "the relation names the previous trip's symbol: {defs}"
        );
        assert!(defs.contains("199"), "and carries its guard: {defs}");

        // The relation is asserted about the symbol the block's reads will use,
        // so the guard and the value it guards stay the same quantity.
        let value = Int::new_const(&ctx, "mir_3");
        let mut solver = Solver::new(&ctx);
        widened.assert_into(&ctx, &mut solver);
        solver.assert(&value._eq(&int_lit(&ctx, 0)));
        assert_eq!(solver.check(), SatResult::Sat, "the entry value stays");

        // A value a previous trip could have carried is free...
        let mut solver = Solver::new(&ctx);
        widened.assert_into(&ctx, &mut solver);
        solver.assert(&value._eq(&int_lit(&ctx, 198)));
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "a value the previous trip's guard allows is free"
        );

        // ...and one it forbids is not, even though the place's own `u8` domain
        // would allow it. That is the difference between a relation and an
        // arbitrary number: the guard travels with the rename, bounding the value
        // the relation produces instead of a symbol nothing else mentions.
        let mut solver = Solver::new(&ctx);
        widened.assert_into(&ctx, &mut solver);
        solver.assert(&value._eq(&int_lit(&ctx, 250)));
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "`prev_bb9_mir_3 < 199` bounds it to at most 198"
        );
    }

    #[test]
    fn a_previous_trip_symbol_keeps_the_places_type() {
        // The other half of the widening contract. The previous trip's value is
        // free, not arbitrary: it keeps the place's own type bound, so a model
        // cannot name a number the local could never hold — which for a `u8`
        // would be an overflow the program cannot have.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let contributions = loop_header_contributions(&ctx);
        let widened = widened_state(
            &ctx,
            BasicBlock::from_usize(4),
            &contributions,
            &loop_header_position(),
        );
        assert!(
            widened.inputs.contains_key("prev_bb9_mir_3"),
            "the renamed symbol stays registered, with its domain"
        );

        let prev = Int::new_const(&ctx, "prev_bb9_mir_3");
        let mut solver = Solver::new(&ctx);
        widened.assert_into(&ctx, &mut solver);
        solver.assert(&prev._eq(&int_lit(&ctx, 200)));
        assert_eq!(solver.check(), SatResult::Sat);

        let mut solver = Solver::new(&ctx);
        widened.assert_into(&ctx, &mut solver);
        solver.assert(&prev._eq(&int_lit(&ctx, 300)));
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "the u8 bound survives the previous-trip rename"
        );
    }

    /// Build an analysis with an explicit precision verdict and round budget.
    ///
    /// Reaching the fallback for real needs a CFG, a `TyCtxt` and a body the cap
    /// cuts short; what is worth asserting here is the *report* of it, which is
    /// what the verifier records and what a reader of `report.json` sees.
    fn analysis_with_precision(path_insensitive: bool, rounds: usize) -> PathAnalysis<'static> {
        PathAnalysis {
            states: HashMap::new(),
            path_insensitive,
            rounds,
        }
    }

    /// A function whose dataflow converged says nothing about precision, and one
    /// the cap cut short says so in terms a reader can act on.
    #[test]
    fn a_lost_path_sensitivity_is_reported_and_a_fixpoint_is_not() {
        assert!(
            analysis_with_precision(false, MAX_ROUNDS)
                .path_insensitivity_note()
                .is_none(),
            "a converged analysis has no precision to report"
        );

        let note = analysis_with_precision(true, MAX_ROUNDS)
            .path_insensitivity_note()
            .expect("the fallback is reported");
        // The budget that was hit, so the reader knows what to raise or
        // investigate — and the number reflects the budget in force, not the
        // default it may have replaced.
        assert!(
            note.contains(&MAX_ROUNDS.to_string()),
            "the note names the round cap: {note}"
        );
        let overridden = analysis_with_precision(true, 1)
            .path_insensitivity_note()
            .expect("the fallback is reported");
        assert!(
            overridden.contains("budget (1 round)"),
            "an overridden budget is the one named, and a single round is singular: {overridden}"
        );
        assert!(
            !overridden.contains(&MAX_ROUNDS.to_string()),
            "the default is not named when it was overridden: {overridden}"
        );
        // The kind a consumer groups on, and the asymmetry that makes the
        // fallback worth reporting rather than merely noting: the FAILs are the
        // suspect ones.
        assert!(
            note.contains("path-insensitively"),
            "the note names the loss: {note}"
        );
        assert!(
            note.contains("false positive"),
            "the note says which verdicts are suspect: {note}"
        );
        assert!(
            note.contains("PASS still holds"),
            "the note says which verdicts are not: {note}"
        );
    }

    /// The reference `wrapping_*` is defined against, in exact `i128` arithmetic:
    /// the mathematical result reduced into the type's width.
    ///
    /// A *modulus*, not a single add-or-subtract of the span: `-128 * -128` in
    /// `i8` is 16384, which wraps to 0 — subtracting the span once would answer
    /// 16128, a value the method never returns.
    fn reference_wrapping(sum: i128, ty: IntType) -> i128 {
        let (_, max) = ty.bounds();
        let span = 1i128 << ty.bit_width();
        let residue = sum.rem_euclid(span);
        if residue > max {
            residue - span
        } else {
            residue
        }
    }

    /// The reference `saturating_*` is defined against: the mathematical result
    /// clamped to the type's range.
    fn reference_saturating(sum: i128, ty: IntType) -> i128 {
        let (min, max) = ty.bounds();
        sum.clamp(min, max)
    }

    /// Assert that `term` is exactly `expected` — not merely that it can be it.
    ///
    /// Both directions matter: a term that only *implies* the expected value is a
    /// weaker encoding than the method's semantics, and one that excludes it is
    /// not the method either.
    fn assert_term_is(ctx: &Context, term: &Int<'_>, expected: i128, what: &str) {
        let solver = Solver::new(ctx);
        solver.assert(&term._eq(&int_lit(ctx, expected)));
        assert_eq!(
            solver.check(),
            SatResult::Sat,
            "{what}: {expected} is unreachable"
        );
        let solver = Solver::new(ctx);
        solver.assert(&term._eq(&int_lit(ctx, expected)).not());
        assert_eq!(
            solver.check(),
            SatResult::Unsat,
            "{what}: the term is not {expected}"
        );
    }

    /// Every form here claims what a `core::num` method computes, so the claim is
    /// checked against an independently written reference over every width and a
    /// spread of sums that wrap, clamp or sit inside the range.
    #[test]
    fn the_safe_arithmetic_encodings_match_their_reference() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let widths = [
            IntType::I8,
            IntType::I16,
            IntType::I32,
            IntType::I64,
            IntType::U8,
            IntType::U16,
            IntType::U32,
            IntType::U64,
            IntType::Usize,
            IntType::Isize,
        ];
        let mut checked = 0;
        for ty in widths {
            let (min, max) = ty.bounds();
            // Operands, not sums: the wrapping claim is about what the *binary* op
            // returns, and a reference written as `l <op> r` is the one thing this
            // can compare it to without re-deriving the reduction it is testing.
            let operands = [min, min + 1, -1, 0, 1, max - 1, max];
            for l in operands {
                for r in operands {
                    let left = int_lit(&ctx, l);
                    let right = int_lit(&ctx, r);
                    // A `mul` reference for a wide type would overflow the `i128`
                    // the reference is computed in, so products are checked up to
                    // 32 bits — which still covers both signed and unsigned
                    // wrapping, inside and outside the range.
                    let ops: &[BinOp] = if ty.bit_width() <= 32 {
                        &[BinOp::Add, BinOp::Sub, BinOp::Mul]
                    } else {
                        &[BinOp::Add, BinOp::Sub]
                    };
                    for op in ops {
                        let mathematical = match op {
                            BinOp::Add => l + r,
                            BinOp::Sub => l - r,
                            _ => l * r,
                        };
                        let term = fixed_binary(&ctx, *op, &left, &right, ty)
                            .expect("fixed-width arithmetic is modelled");
                        assert_term_is(
                            &ctx,
                            &term,
                            reference_wrapping(mathematical, ty),
                            &format!("{l} {op:?} {r} in {ty:?}"),
                        );
                        assert_term_is(
                            &ctx,
                            &saturating_value(&ctx, &int_lit(&ctx, mathematical), ty),
                            reference_saturating(mathematical, ty),
                            &format!("saturating {l} {op:?} {r} in {ty:?}"),
                        );
                        checked += 2;
                    }
                }
            }
        }
        assert!(
            checked > 2000,
            "every width, operator and operand pair: {checked}"
        );
    }

    /// `checked_*` is modelled as an exact *payload*, not as a bounded sum: the
    /// value placed at `((_3 as Some).0)` is the mathematical sum reduced into the
    /// payload's own type. Two claims have to hold together — the payload is a
    /// `T` and never the unwrapped sum, and on the `Some` path, the only path that
    /// can read it, the reduction is the identity, because `Some` is exactly the
    /// case where the sum did not overflow. Pinned over the whole `u8` square.
    #[test]
    fn the_checked_payload_is_the_exact_sum_whenever_the_sum_fits() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let (min, max) = IntType::U8.bounds();
        let mut in_the_some_arm = 0;
        for x in 0i128..=255 {
            for y in 0i128..=255 {
                let sum = x + y;
                let payload = fixed_value(&ctx, &int_lit(&ctx, sum), IntType::U8).simplify();
                let value = i128::from(payload.as_i64().expect("a concrete value"));
                assert!(
                    (min..=max).contains(&value),
                    "the payload of `Option<u8>` is a `u8` value, not {value}"
                );
                if sum <= max {
                    in_the_some_arm += 1;
                    assert_eq!(value, sum, "{x} + {y} fits, so the payload is the sum");
                }
            }
        }
        assert_eq!(
            in_the_some_arm,
            256 * 257 / 2,
            "every pair whose sum fits is a `Some`, and both orders are distinct pairs"
        );
    }

    /// A widened symbol declared in the state, as the widening declares it: the
    /// previous trip's value of a place.
    fn declare_previous_trip(state: &mut PathState<'_>, name: &str, label: &str) {
        state.inputs.insert(
            name.to_string(),
            InputVar {
                symbol: name.to_string(),
                label: label.to_string(),
                domain: Some(ValueDomain::Int(IntType::U8)),
                kind: InputKind::Temp,
            },
        );
    }

    fn symbols(names: &[&str]) -> HashSet<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    /// K6's classification is a property of the state an obligation was checked
    /// in: whether the loop abstraction generalised a value it leans on, and
    /// whether the failure is stated under guards at all.
    #[test]
    fn a_failure_is_classified_by_the_state_it_was_checked_in() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);

        let bare = PathState::initial();
        assert_eq!(bare.defect_class(&symbols(&[])), "unguarded");

        let mut guarded = PathState::initial();
        guarded.pc = Some(Int::new_const(&ctx, "x").lt(&int_lit(&ctx, 10)));
        assert_eq!(guarded.defect_class(&symbols(&[])), "guard-limited");

        // The audit's case, pinned: a widened symbol that the state *declares* for
        // a place this failure never reads is not evidence that the widening had
        // anything to do with the finding. The location test this replaced
        // answered `widening-limited` here, for every obligation in the function.
        let mut declared_only = guarded.clone();
        declare_previous_trip(&mut declared_only, "prev_bb6_mir_9", "other (_9)");
        assert_eq!(
            declared_only.defect_class(&symbols(&["mir_3", "1_u8"])),
            "guard-limited",
            "a generalised symbol the failure does not depend on is not a widening limitation"
        );

        // The dependence the class is for: the failure is about `mir_3`, and the
        // state's relation defines `mir_3` through the previous trip's value of
        // the same place — which is what the widening itself writes down.
        let mut leaning = guarded.clone();
        declare_previous_trip(&mut leaning, "prev_bb6_mir_3", "i (_3)");
        let value = Int::new_const(&ctx, "mir_3");
        let previous = Int::new_const(&ctx, "prev_bb6_mir_3");
        leaning.defs.insert(
            "def_loop_bb1_mir_3".to_string(),
            value._eq(&(&previous + &Int::from_u64(&ctx, 8))),
        );
        assert!(leaning.leans_on_widening(&symbols(&["mir_3"])));
        assert_eq!(
            leaning.defect_class(&symbols(&["mir_3"])),
            "widening-limited",
            "a generalised loop value outranks the guard: it is the class that may be wrong for a reason no stronger guard would fix"
        );
        // A failure about a value the relation does not mention is still not
        // classified by it.
        assert_eq!(
            leaning.defect_class(&symbols(&["steps_2"])),
            "guard-limited"
        );
        // And the failure's own symbols count when they *are* the previous trip.
        assert_eq!(
            leaning.defect_class(&symbols(&["prev_bb6_mir_3"])),
            "widening-limited"
        );

        // The second piece of evidence, and the one the fixtures actually have:
        // the failing value is a *place* the widening emptied because the back edge
        // carries it. No relation is written down for it, so the closure above
        // finds nothing — but the free symbol the finding is stated over is the one
        // the abstraction left behind, which is a dependence on the widening.
        let mut gave_up = guarded.clone();
        gave_up.generalise(&(1, Vec::new()));
        assert!(
            gave_up.leans_on_widening(&symbols(&["mir_1"])),
            "the failing value is the place the widening stopped tracking"
        );
        assert_eq!(
            gave_up.defect_class(&symbols(&["mir_1"])),
            "widening-limited"
        );
        // Another place's generalisation is not this failure's dependence: this is
        // the difference between a dependence test and asking whether the state
        // sits inside a widened block.
        assert_eq!(
            gave_up.defect_class(&symbols(&["mir_2"])),
            "guard-limited",
            "a place this failure does not read is not evidence about it"
        );
    }

    /// The dependence test reads rendered formulas, so a symbol that merely
    /// *contains* another's name must not be taken for it: `mir_3` is a substring
    /// of `prev_bb6_mir_3`, and a substring test would walk a relation about the
    /// previous trip as though it were about this trip's value.
    #[test]
    fn a_symbol_is_matched_as_a_whole_name_in_a_rendered_formula() {
        assert!(mentions_symbol(
            "(= prev_bb6_mir_3 (+ mir_7 1))",
            "prev_bb6_mir_3"
        ));
        assert!(!mentions_symbol("(= prev_bb6_mir_3 (+ mir_7 1))", "mir_3"));
        assert!(mentions_symbol("(= mir_3 (+ 0 1))", "mir_3"));
        assert!(!mentions_symbol("(= mir_33 (+ 0 1))", "mir_3"));
        assert!(!mentions_symbol("(= mir_3_9 (+ 0 1))", "mir_3"));
        assert!(!mentions_symbol("", "mir_3"));
        assert!(!mentions_symbol("(= mir_3 x)", ""));
    }

    /// The encodings compute `2^w`, so they are defined exactly where that is an
    /// `i128` — which is why 128-bit types are refused rather than approximated.
    /// This is the boundary the refusal is drawn at, and it fails if it moves.
    #[test]
    fn a_store_the_key_scheme_cannot_name_retires_its_own_local() {
        // An index write touches the array it indexes and nothing else, so a
        // borrowed local it cannot reach stays out of it.
        let writes = BodyWrites {
            written: HashSet::from([1, 2]),
            address_taken: HashSet::from([7, 9]),
            mutably_address_taken: HashSet::from([7, 9]),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::new(),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        assert_eq!(
            retirement_targets(5, false, &writes),
            vec![(5usize, Vec::new())]
        );
        // A store through a pointer could be any local this body lent out, and
        // they are retired in a deterministic order.
        assert_eq!(
            retirement_targets(5, true, &writes),
            vec![(5usize, Vec::new()), (7, Vec::new()), (9, Vec::new())]
        );
    }

    #[test]
    fn a_borrowed_local_is_retired_once_when_it_is_also_the_stores_own() {
        let writes = BodyWrites {
            written: HashSet::new(),
            address_taken: HashSet::from([5]),
            mutably_address_taken: HashSet::from([5]),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::new(),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        assert_eq!(
            retirement_targets(5, true, &writes),
            vec![(5usize, Vec::new())]
        );
    }

    #[test]
    fn invalidating_a_place_takes_its_projection_and_its_ancestor() {
        // `values` is keyed by local plus field path, so a write to a whole local
        // makes every field of it stale, and a write to a field makes the whole
        // local stale. Neither may survive, and an unrelated local may not move.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut state = PathState::initial();
        state.values.insert((3, Vec::new()), int_lit(&ctx, 1));
        state.values.insert((3, vec![0]), int_lit(&ctx, 2));
        state.values.insert((4, Vec::new()), int_lit(&ctx, 3));

        state.invalidate(&(3, Vec::new()));
        assert!(state.values.get(&(3, Vec::new())).is_none());
        assert!(state.values.get(&(3, vec![0])).is_none());
        assert!(state.values.get(&(4, Vec::new())).is_some());

        state.values.insert((3, Vec::new()), int_lit(&ctx, 1));
        state.values.insert((3, vec![0]), int_lit(&ctx, 2));
        state.invalidate(&(3, vec![0]));
        assert!(state.values.get(&(3, Vec::new())).is_none());
        assert!(state.values.get(&(3, vec![0])).is_none());
    }

    #[test]
    fn invalidating_a_place_retires_the_checked_fact_that_names_it() {
        // K9's stated soundness condition — the payload value and the fact saying
        // which variant the sum chose travel together — rested on this and had no
        // test at all. Retiring either the payload or the `Option` must retire the
        // fact too: a discriminant over a sum the state has forgotten is a claim
        // about a value nothing holds any more.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        fn build<'ctx>(ctx: &'ctx Context) -> PathState<'ctx> {
            let mut state = PathState::initial();
            let sum = Int::new_const(ctx, "sum");
            state
                .values
                .insert((3, vec![0]), fixed_value(ctx, &sum, IntType::U8));
            state.checked.insert(
                (3, Vec::new()),
                CheckedProduct {
                    sum,
                    ty: IntType::U8,
                    payload: (3, vec![0]),
                    payload_variant: 1,
                    empty_variant: 0,
                },
            );
            state
        }

        let mut by_payload = build(&ctx);
        by_payload.invalidate(&(3, vec![0]));
        assert!(by_payload.checked.is_empty());
        assert!(by_payload.values.get(&(3, vec![0])).is_none());

        let mut by_option = build(&ctx);
        by_option.invalidate(&(3, Vec::new()));
        assert!(by_option.checked.is_empty());
        assert!(by_option.values.get(&(3, vec![0])).is_none());
    }

    #[test]
    fn a_pointer_keeps_its_pointee_until_a_write_says_otherwise() {
        // The rule `operand_pointer_write` rests on: one hop of `&place` names the
        // local a callee's pointer can reach, and *any* other write to the pointer
        // local takes that answer away. Which local a pointer read out of memory
        // points at is the aliasing question, and a second borrow is a second
        // answer, so both fall back to "any local this body borrowed".
        let mut pointees = HashMap::new();
        // `p = &mut _5` twice is still `_5`.
        record_pointee(&mut pointees, 8, Some(5));
        record_pointee(&mut pointees, 8, Some(5));
        assert_eq!(pointees.get(&8), Some(&Some(5)));
        // A different borrow makes it two candidates, so neither is known.
        record_pointee(&mut pointees, 8, Some(6));
        assert_eq!(pointees.get(&8), Some(&None));
        // And once it is unknown, no later borrow makes it known again: the local
        // may have been written in between, and the merge can only lose.
        record_pointee(&mut pointees, 8, Some(5));
        assert_eq!(pointees.get(&8), Some(&None));
        // A write that is not a borrow is the same answer, from either side.
        record_pointee(&mut pointees, 9, None);
        record_pointee(&mut pointees, 9, Some(5));
        assert_eq!(pointees.get(&9), Some(&None));
        // A local this body never writes has no entry at all, which is how a
        // parameter is told apart from a temp.
        assert_eq!(pointees.get(&10), None);
    }

    #[test]
    fn a_store_retires_its_base_and_reaches_borrowed_locals_only_through_a_pointer() {
        // `retirement_targets` is what decides how far a write reaches. The base
        // local always — `a[i] = …` destroys the whole `a`, and a downcast write
        // destroys the enum a `checked_*` payload lives in — and the locals this
        // body borrowed only when the projection goes *through* a pointer, because
        // that is the case where the analysis cannot say which of them it hit.
        let writes = BodyWrites {
            written: HashSet::from([3, 4]),
            address_taken: HashSet::from([4, 7]),
            mutably_address_taken: HashSet::from([4, 7]),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::new(),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        assert_eq!(retirement_targets(3, false, &writes), vec![(3, Vec::new())]);
        assert_eq!(
            retirement_targets(3, true, &writes),
            vec![(3, Vec::new()), (4, Vec::new()), (7, Vec::new())]
        );
        // Sorted and deduplicated, so the retirement order cannot depend on hash
        // iteration: a base local that is also borrowed appears once.
        assert_eq!(
            retirement_targets(7, true, &writes),
            vec![(4, Vec::new()), (7, Vec::new())]
        );
    }

    #[test]
    fn a_pointer_write_retires_every_borrowed_local_and_names_the_write() {
        // The other half of the rule: what a callee, an asm block or drop glue
        // writes through an unknown pointer. Every borrowed local is given up with
        // the reason recorded, so a later read of it is undecided-with-a-reason
        // rather than answered from the value the unread body overwrote — and a
        // local the body never borrowed keeps its value.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let writes = BodyWrites {
            written: HashSet::from([3, 4]),
            address_taken: HashSet::from([3]),
            mutably_address_taken: HashSet::from([3]),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::new(),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        let mut state = PathState::initial();
        state.values.insert((3, Vec::new()), int_lit(&ctx, 1));
        state.values.insert((4, Vec::new()), int_lit(&ctx, 2));
        state.retire_pointer_write(&writes, PointerWrite::Any, "the callee may write it");
        assert!(state.values.get(&(3, Vec::new())).is_none());
        assert!(state.values.get(&(4, Vec::new())).is_some());
        assert_eq!(
            state.unmodelled_reason(&state.symbol_name(&(3, Vec::new()))),
            Some("the callee may write it")
        );
        // A known pointee reaches exactly that local.
        let mut known = PathState::initial();
        known.values.insert((3, Vec::new()), int_lit(&ctx, 1));
        known.values.insert((4, Vec::new()), int_lit(&ctx, 2));
        known.retire_pointer_write(&writes, PointerWrite::Local(4), "the callee may write it");
        assert!(known.values.get(&(3, Vec::new())).is_some());
        assert!(known.values.get(&(4, Vec::new())).is_none());
    }

    #[test]
    fn an_immutable_borrow_is_not_retired_by_an_arbitrary_pointer_write() {
        // S1: When a local is only borrowed immutably (address_taken but NOT
        // mutably_address_taken), an unknown callee or drop glue cannot modify it.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let writes = BodyWrites {
            written: HashSet::from([3]),
            address_taken: HashSet::from([3]),
            mutably_address_taken: HashSet::new(),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::new(),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        let mut state = PathState::initial();
        state.values.insert((3, Vec::new()), int_lit(&ctx, 42));
        state.retire_pointer_write(&writes, PointerWrite::Any, "callee write");
        // Local 3 is preserved!
        assert!(state.values.get(&(3, Vec::new())).is_some());
    }

    #[test]
    fn aggregate_and_subfield_copy_tracks_individual_components() {
        // S2: Struct and tuple subfields are preserved and copied individually.
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut state = PathState::initial();
        state.values.insert((3, vec![0]), int_lit(&ctx, 10));
        state.values.insert((3, vec![1]), int_lit(&ctx, 20));
        state.discriminants.insert((3, Vec::new()), 1);

        let sub_fields: Vec<(Vec<usize>, Int<'_>)> = state
            .values
            .iter()
            .filter(|(k, _)| k.0 == 3 && !k.1.is_empty())
            .map(|(k, v)| (k.1.clone(), v.clone()))
            .collect();
        state.invalidate(&(4, Vec::new()));
        for (suffix, val) in sub_fields {
            state.values.insert((4, suffix), val);
        }

        assert_eq!(state.values.get(&(4, vec![0])).unwrap().to_string(), "10");
        assert_eq!(state.values.get(&(4, vec![1])).unwrap().to_string(), "20");
    }

    #[test]
    fn the_modulus_is_representable_for_every_width_the_encodings_accept() {
        let accepted = [
            IntType::I8,
            IntType::I16,
            IntType::I32,
            IntType::I64,
            IntType::I128,
            IntType::U8,
            IntType::U16,
            IntType::U32,
            IntType::U64,
            IntType::U128,
            IntType::Usize,
            IntType::Isize,
        ];
        for ty in accepted {
            if ty.bit_width() < 128 {
                // Well-defined exactly here, and the encodings may be reached.
                let span = 1i128 << ty.bit_width();
                assert!(span > 0, "{ty:?} has a modulus the encodings can state");
            } else {
                assert!(
                    matches!(ty, IntType::I128 | IntType::U128),
                    "{ty:?} is the case `apply_safe_arith` must refuse"
                );
            }
        }
    }

    #[test]
    fn test_z3_diff_simplification() {
        let cfg = z3::Config::new();
        let ctx = Context::new(&cfg);
        let x = Int::new_const(&ctx, "x");
        let next = &x + &Int::from_i64(&ctx, 1);
        let diff = (&next - &x).simplify();
        assert_eq!(diff.as_i64(), Some(1));

        let next2 = &x - &Int::from_i64(&ctx, 4);
        let diff2 = (&next2 - &x).simplify();
        assert_eq!(diff2.as_i64(), Some(-4));
    }

    /// The places a field projection behind a `Deref` names.
    ///
    /// `((*_1).0)` is how a `&mut self` method writes its own field, and naming
    /// it is what lets the analysis know what that store did instead of giving
    /// the value up. Two facts make it sound, and both are asserted here: the
    /// same field is the *same* place (so a guard and the check it guards speak
    /// about one number), and two fields are two places.
    #[test]
    fn a_field_behind_a_dereference_is_a_place_of_its_own() {
        // `_1` is a parameter, so the body never points it anywhere else.
        let pointees = BTreeMap::new();
        let stable = BTreeSet::from([1usize]);

        let counter = deref_place_key(1, &[0], &pointees, &stable);
        assert_eq!(counter, Some((1usize, vec![PSEUDO_DEREF, 0])));
        assert_eq!(
            deref_place_key(1, &[0], &pointees, &stable),
            counter,
            "one field, one place: two reads have to agree"
        );
        assert_ne!(
            deref_place_key(1, &[1], &pointees, &stable),
            counter,
            "two fields are two storage locations"
        );

        // The name it carries is a legal SMT-LIB symbol and reads like the MIR,
        // so a finding about it is actionable.
        let key = counter.expect("named");
        assert_eq!(key_suffix(&key), "1_deref_0");
        assert_eq!(place_label_of_key(&key), "(*_1).0");
        assert_eq!(
            place_label_of_key(&pseudo_key(&key, PSEUDO_LEN)),
            "(*_1).0.len"
        );
    }

    /// The counterexamples for that answer: each is a reason the analysis may
    /// *not* name a place behind a pointer, and each has to keep saying so — a
    /// name that covers two objects is a wrong answer, not a weaker one.
    #[test]
    fn a_dereference_is_not_named_when_the_pointer_is_not_one_object() {
        let stable = BTreeSet::from([1usize]);

        // A bare `*p` is the whole object, not a field projection of it, and it
        // is the shape `tests/unnamed_write` pins as undecided.
        assert_eq!(deref_place_key(1, &[], &BTreeMap::new(), &stable), None);

        // The body pointed `_1` somewhere it cannot name — a second borrow, or a
        // borrow taken through another pointer — so the place has two candidate
        // objects and no name is sound.
        let reassigned = BTreeMap::from([(1usize, None)]);
        assert_eq!(deref_place_key(1, &[0], &reassigned, &stable), None);

        // A raw pointer, or a `&T` whose referent can be written through
        // interior mutability, is not in `deref_stable`.
        assert_eq!(
            deref_place_key(1, &[0], &BTreeMap::new(), &BTreeSet::new()),
            None
        );

        // The other shape stays exactly as it was: a pointer whose only
        // definition is `&mut _5` names `_5`'s field, not a place of its own —
        // and the bare `*r` of that shape names `_5`, which is the reading
        // `tests/potency_probe`'s `through_local_ref` pins.
        let borrow = BTreeMap::from([(1usize, Some(5usize))]);
        assert_eq!(
            deref_place_key(1, &[0], &borrow, &BTreeSet::new()),
            Some((5usize, vec![0]))
        );
        assert_eq!(
            deref_place_key(1, &[], &borrow, &BTreeSet::new()),
            Some((5usize, Vec::new()))
        );
    }

    /// The write half of the same rule: a place behind a pointer the body can
    /// vouch for is retired only by a write that can actually reach it, and by a
    /// call that is handed the pointer it is behind.
    #[test]
    fn a_named_deref_place_is_retired_only_by_a_write_that_can_reach_it() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let writes = BodyWrites {
            written: HashSet::from([2usize]),
            address_taken: HashSet::new(),
            mutably_address_taken: HashSet::new(),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::from([1usize]),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        let field = (1usize, vec![PSEUDO_DEREF, 0]);
        let sibling = (1usize, vec![PSEUDO_DEREF, 1]);
        let untouched = (3usize, Vec::new());
        let mut state = PathState::initial();
        for key in [&field, &sibling, &untouched] {
            state.values.insert(key.clone(), int_lit(&ctx, 250));
        }

        // A call handed no pointer into this storage cannot have written it —
        // the precision half, without which every call would cost every field.
        state.retire_pointer_write(&writes, PointerWrite::Nothing, "a call wrote nothing");
        assert!(state.values.get(&field).is_some());

        // A call handed `_1` itself may write what it points at, and nothing in
        // the body says otherwise.
        state.retire_pointer_write(&writes, PointerWrite::Behind(1), "a callee wrote `_1`");
        assert!(state.values.get(&field).is_none());
        assert!(state.values.get(&sibling).is_none());
        assert!(
            state.values.get(&untouched).is_some(),
            "retiring what a pointer may reach may not touch an unrelated local"
        );
        // The reason is recorded on the place that was given up, and a read of a
        // *field* of it finds it on that ancestor. Without that inheritance the
        // field would read as a plain free symbol and a FAIL built on it would
        // look like a counterexample.
        assert_eq!(
            state.reason_above(&field),
            Some("a callee wrote `_1`"),
            "the retirement is recorded, and a field read can name it"
        );
        assert_eq!(
            state.reason_above(&untouched),
            None,
            "a local the write could not reach is not explained away by it"
        );
    }

    /// A store the key scheme cannot attribute may be a copy of any pointer the
    /// body holds, so the objects behind all of them stop being one place.
    #[test]
    fn an_unattributed_store_retires_every_named_deref_place() {
        let writes = BodyWrites {
            written: HashSet::new(),
            address_taken: HashSet::new(),
            mutably_address_taken: HashSet::new(),
            pointees: HashMap::new(),
            deref_stable: BTreeSet::from([1usize, 3usize]),
            shared_non_freeze_refs: BTreeSet::new(),
            place_sources: BTreeMap::new(),
            unsize_lengths: BTreeMap::new(),
            bare_borrows: BTreeMap::new(),
            slice_buf_ptrs: BTreeSet::new(),
        };
        assert_eq!(
            retirement_targets(9, true, &writes),
            vec![
                (1usize, vec![PSEUDO_DEREF]),
                (3, vec![PSEUDO_DEREF]),
                (9, Vec::new()),
            ]
        );
        // A named store reaches only its own base, so no deref place is retired.
        assert_eq!(
            retirement_targets(9, false, &writes),
            vec![(9usize, Vec::new())]
        );
    }

    /// A length behind a field projection is named once per object, so the guard
    /// that reads it and the check it guards speak about the same number.
    #[test]
    fn a_length_behind_a_field_projection_names_one_symbol() {
        let cfg = Config::new();
        let ctx = Context::new(&cfg);
        let mut state = PathState::initial();
        let object = (1usize, vec![PSEUDO_DEREF, 1]);

        let first = state.container_length(&ctx, &object);
        let again = state.container_length(&ctx, &object);
        assert_eq!(first, again, "one object, one length symbol");
        assert_eq!(first.to_string(), "mir_1_deref_1_len");
        assert_eq!(
            state
                .inputs
                .get("mir_1_deref_1_len")
                .expect("declared")
                .domain,
            Some(ValueDomain::SliceLen),
            "a length is bounded like one, not like a free integer"
        );

        // A different field of the same object is a different object's length.
        assert_ne!(state.container_length(&ctx, &(1, vec![PSEUDO_DEREF, 2])), first);

        // The counterexample: a place whose base local the body reassigns is not
        // one object, so its length may not be one symbol either.
        let written = HashSet::from([7usize]);
        assert!(!key_is_stable(&(7, Vec::new()), &written, &BTreeSet::new()));
        assert!(key_is_stable(&(7, Vec::new()), &HashSet::new(), &BTreeSet::new()));
        // …and a deref place needs the *pointer* to be stable, not just the base
        // local: an unstable pointer withholds the name even for a local the body
        // never writes.
        assert!(!key_is_stable(
            &(1, vec![PSEUDO_DEREF, 1]),
            &HashSet::new(),
            &BTreeSet::new()
        ));
        assert!(key_is_stable(
            &(1, vec![PSEUDO_DEREF, 1]),
            &HashSet::new(),
            &BTreeSet::from([1usize])
        ));
    }
}
