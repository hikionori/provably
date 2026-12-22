//! Exchange format shared by the pinned rustc sidecar and the verifier.
//! This is an input to verification, never a proof certificate.
//! Version changes are required for both structural and semantic changes.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

pub const VERSION: u32 = 9;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crate {
    pub source: String,
    pub version: u32,
    pub name: String,
    pub pointer_width: u8,
    pub target: String,
    pub host_target: bool,
    pub linkage: Linkage,
    pub bodies: Vec<Body>,
    pub adts: Vec<Adt>,
}

/// Public, monomorphic free functions and direct structural calls. Rustc's
/// strict version hash (SVH) changes when the crate or upstream code changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linkage {
    pub svh: String,
    /// Filled by the CLI from the fresh Cargo artifact for a checked rlib.
    pub rmeta: Option<PathBuf>,
    /// Compiler DefPathHash to local body name.
    pub exports: BTreeMap<String, String>,
    /// Exact external MIR call key to metadata loaded by rustc.
    pub imports: BTreeMap<String, Import>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    pub rmeta: PathBuf,
    pub svh: String,
    pub def_hash: String,
    /// Return type, then argument types.
    pub signature: Vec<Ty>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adt {
    pub name: String,
    pub docs: Vec<String>,
    pub kind: String,
    pub needs_drop: bool,
    pub discriminant_ty: Ty,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
    pub discriminant: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub name: String,
    pub docs: Vec<String>,
    pub arg_names: Vec<String>,
    pub span: Span,
    pub args: usize,
    /// Return place, then arguments, then temporaries.
    pub locals: Vec<Ty>,
    /// Indexed by MIR local. None for unnamed, projected or ambiguous bindings.
    pub local_names: Vec<Option<String>>,
    pub blocks: Vec<Block>,
    /// No body with an extraction error may be used to discharge a goal.
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ty {
    Bool,
    Int(String),
    Unit,
    Tuple(Vec<Ty>),
    Array(Box<Ty>, usize),
    /// Pointee and mutability.
    Ref(Box<Ty>, bool),
    /// Element followed by the compiler-recognized library type.
    Sequence(Box<Ty>, String),
    /// Box<scalar, Global>, admitted only behind an input reference.
    Boxed(Box<Ty>),
    /// Exact finite maps indexed by bool, Unit denotes a set.
    BoolMap(Box<Ty>, String),
    Adt(String),
    Unsupported(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub assigns: Vec<Assign>,
    pub term: Term,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assign {
    pub dest: Place,
    pub value: Rvalue,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub local: usize,
    pub projection: Vec<Proj>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Proj {
    Deref,
    Field(usize),
    /// Local containing the index.
    Index(usize),
    Downcast(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Copy(Place),
    Move(Place),
    /// Signed values use signed decimal, bool uses true or false.
    Const(String, Ty),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rvalue {
    Use(Op),
    Binary(String, Op, Op),
    Unary(String, Op),
    Cast(Op, Ty),
    /// The tag is `tuple`, `array` or `adt:<variant index>`.
    Aggregate(String, Vec<Op>),
    Ref(Place, bool),
    Discriminant(Place),
    Len(Place),
    /// A modeled primitive selected by compiler identity and concrete type.
    Model(String, Vec<Op>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Term {
    Goto(usize),
    Return,
    Unreachable,
    /// Raw u128 switch bits in decimal, then otherwise block.
    Switch(Op, Vec<(String, usize)>, usize),
    Assert(Op, bool, String, usize),
    Call(String, Vec<Op>, Place, Option<usize>),
    Drop(Place, usize),
}
