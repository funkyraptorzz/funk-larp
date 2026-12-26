//! The pack's programs on NVIDIA's cards: constants are read at rows the driver cannot know.
//!
//! The tool that made the pack took constants out of the engine's tables. Its programs read them from constant buffers that are bound by their address
//! (`b128, space1` and on), at rows that are written in the code. NVIDIA's driver gives old values for some reads like that in the programs of a graphics
//! pipeline (seen with drivers 566 to 621 on generations 20 to 50): what stood there for another draw. Then clothes, leaves, textures or windows look like
//! something else for a frame. Where the driver cannot tell the row when it compiles the program, the value is always right.
//!
//! The tool knew that, but only for a program's own words (`b0`): their rows have a nought added that we set for each draw ([`super::plan::Source::Zero`]).
//! The nought itself is read at a row that is written in the code, though, and in another program some other word stands at that place. So where the driver
//! gives an old value for the nought, it may be that word, and all rows are wrong at once. (Regular Fidelity lost leaves and whole buildings to that on an RTX
//! 4090, and has a place since where nothing but the nought ever stands: 07f4173.)
//!
//! Here a finished program gets a nought that is one whatever the driver gives: a word is read, and unless it is one of two certain numbers, which no such
//! word ever is, what comes of it is 0 ([`Body::new`]). The driver cannot work that out, so to it the nought may be anything. This one is added to each row
//! that is written in the code, once, and stands in the place of the tool's nought. Nothing else changes, what is read is the same. Compute programs stay as
//! they are, and so do all programs with cards that are not NVIDIA's.
//!
//! The programs for drawing that Fidelity's translator makes ([`super::fidelity`]) go through here as well. They read the engine's constants in another way,
//! but their own words as the tool has it: with a nought added that is read at a row written in the code.
//!
//! The nought is LarpCity's (#2811), what it does for constants shiroaki193's (VODKA #3213) and subbon's (VODKA #3894), who do it in the tool.
//!
//! **What a program is here.** A DXIL container with LLVM's bitcode in it, version 3.7: numbers of any width without gaps, in blocks within blocks, each a row
//! of records in forms the module agrees upon with itself. A record of the code is one step. Those that give a value are counted on from the module's functions
//! and constants, and a step names a value by how far back it is, so new values move the numbers of what reaches back over them. The new steps stand before all
//! others. Only the code is written anew, its records in the one form that needs no agreement; everything else is copied. Whatever is not known here is
//! refused, and such a program stays as it is.
//!
//! `LARP_STEADY_CONSTANTS=0` leaves the pack's programs as they are, `1` has this with every card.
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use larp_shader::dxbc::{Container, FourCC};
use larp_shader::dxil::DxilProgram;
use larp_shader::emit;

use super::bindings::Bindings;
use super::plan::Source;

/// Other changes to finished programs, with the reading and the writing that are here.
pub(super) mod every_block;
pub(super) mod probe_words;
pub(super) mod view_numbers;

/// Why a program stays as it is.
pub(super) type Why = &'static str;

const STEADY: &str = "LARP_STEADY_CONSTANTS";
/// Stands in the names of pipelines with a program that goes through here ([`super::compiled`]), which are those of the pack's code. To be another when
/// something else comes out for the same program.
pub(super) const TAG: &[u8] = b"steady constants 1";

/// Whether the pack's programs go through here. (Behind [`super::fidelity::host::tell`], which knows whose the card is.)
pub(super) fn wanted() -> bool {
    match std::env::var(STEADY).as_deref().map(str::trim) {
        Ok("0") => false,
        Ok("1") => true,
        _ => emit::host_nvidia(),
    }
}

/// Whether a program with these bindings may read a constant that matters here.
pub(super) fn concern(bindings: &Bindings) -> bool {
    !bindings.cbvs.is_empty() || !bindings.words.is_empty()
}

/// The code of a program of the pack's as the driver gets it. An error: why it is the one the pack has.
pub(super) fn steady<'a>(code: &'a [u8], bindings: &Bindings) -> (Cow<'a, [u8]>, Result<(), Why>) {
    let nought = bindings.words.iter().find(|(_, from)| *from == Source::Zero).map(|&(word, _)| word);
    match unknown(code, nought) {
        Ok(Some(new)) => (Cow::Owned(new), Ok(())),
        Ok(None) => (Cow::Borrowed(code), Ok(())),
        Err(why) => (Cow::Borrowed(code), Err(why)),
    }
}

/// Constant buffers from here on are those the tool took out of the engine's tables.
const TAKEN_OUT: u64 = super::bindings::FIRST_TAKEN_OUT as u64;
/// Where those are declared, and a program's own words.
const ADDRESS_SPACE: u64 = 1;
const WORDS_SPACE: u64 = 0;
/// A class of resources in DXIL.
const CONSTANT_BUFFER: u64 = 2;

/// Functions of DXIL, by the number each call begins with.
const LOAD_CONSTANTS: u64 = 59;
const ANNOTATE_HANDLE: u64 = 216;
const CREATE_HANDLE: u64 = 217;

/// Kinds of blocks.
const FORMS: u64 = 0;
const MODULE: u64 = 8;
const CONSTANTS: u64 = 11;
const FUNCTION: u64 = 12;
const ATTACHED: u64 = 16;
const TYPES: u64 = 17;

/// Steps: records of a function's block.
const BLOCKS: u64 = 1;
const BINARY: u64 = 2;
const CAST: u64 = 3;
const RETURN: u64 = 10;
const BRANCH: u64 = 11;
const SWITCH: u64 = 12;
const PHI: u64 = 16;
const ROOM: u64 = 19;
const LOAD: u64 = 20;
const EXTRACT: u64 = 26;
const COMPARE: u64 = 28;
const SELECT: u64 = 29;
const CALL: u64 = 34;
const ATOMIC: u64 = 38;
const PLACE: u64 = 43;
const STORE: u64 = 44;
const EXCHANGE: u64 = 46;
/// What a [`BINARY`] step, a [`COMPARE`] step and a [`CAST`] step do.
const ADDS: u64 = 0;
const MULTIPLIES: u64 = 2;
const ANDS: u64 = 10;
const DIFFERS: u64 = 12;
const EQUALS: u64 = 32;
const SPREADS_THE_SIGN: u64 = 2;

/// How a record begins that is in no agreed form, and the width of its numbers.
const PLAIN: u64 = 3;
const NUMBER: u32 = 6;

const SHORT: Why = "it ends too early";
const OTHER: Why = "it is not written the way the pack's are";

/// Bits one behind the other, the lowest of a byte first.
struct Bits<'a> {
    of: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `n`, 32 at the most.
    fn take(&mut self, n: u32) -> Result<u64, Why> {
        let (from, end) = (self.at, self.at + n as usize);
        if n > 32 || end > 8 * self.of.len() {
            return Err(SHORT);
        }
        let word = match self.of[from / 8..].first_chunk::<8>() {
            Some(eight) => u64::from_le_bytes(*eight),
            None => self.of[from / 8..].iter().rev().fold(0, |word, &b| word << 8 | u64::from(b)),
        };
        self.at = end;
        Ok(word >> (from % 8) & ((1 << n) - 1))
    }

    /// A number in parts of `n` bits, of which the highest says that another part follows.
    fn number(&mut self, n: u32) -> Result<u64, Why> {
        let more = 1 << (n - 1);
        let (mut value, mut shift) = (0, 0);
        loop {
            let part = self.take(n)?;
            if shift >= u64::BITS {
                return Err(OTHER);
            }
            value |= (part & (more - 1)) << shift;
            if part & more == 0 {
                return Ok(value);
            }
            shift += n - 1;
        }
    }

    fn to_whole_words(&mut self) {
        self.at = self.at.next_multiple_of(32);
    }
}

/// The same, written.
#[derive(Default)]
struct Written {
    words: Vec<u32>,
    rest: u64,
    bits: u32,
}

impl Written {
    #[inline]
    fn put(&mut self, value: u64, n: u32) {
        self.rest |= value << self.bits;
        self.bits += n;
        if self.bits >= 32 {
            self.words.push(self.rest as u32);
            self.rest >>= 32;
            self.bits -= 32;
        }
    }

    #[inline]
    fn number(&mut self, mut value: u64, n: u32) {
        let more = 1 << (n - 1);
        while value >= more {
            self.put(value & (more - 1) | more, n);
            value >>= n - 1;
        }
        self.put(value, n);
    }

    fn record(&mut self, width: u32, code: u64, numbers: impl ExactSizeIterator<Item = u64>) {
        self.put(PLAIN, width);
        self.number(code, NUMBER);
        self.number(numbers.len() as u64, NUMBER);
        numbers.for_each(|n| self.number(n, NUMBER));
    }

    fn to_whole_words(&mut self) {
        if self.bits > 0 {
            self.words.push(self.rest as u32);
            (self.rest, self.bits) = (0, 0);
        }
    }

    /// A block within one whose records begin with `outer` bits.
    fn block(&mut self, outer: u32, kind: u64, width: u32, words: impl ExactSizeIterator<Item = u32>) {
        self.put(1, outer);
        self.number(kind, 8);
        self.number(width.into(), 4);
        self.to_whole_words();
        self.words.push(words.len() as u32);
        self.words.extend(words);
    }

    /// A block's end, and what stands in it.
    fn end(mut self, width: u32) -> Vec<u32> {
        self.put(0, width);
        self.to_whole_words();
        self.words
    }
}

/// A part of a record's form.
#[derive(Clone, Copy)]
enum Part {
    Always(u64),
    Bits(u32),
    /// As [`Bits::number`].
    Number(u32),
    /// Any number of the part behind it.
    Row,
}

type Form = Rc<[Part]>;

/// A block that is being read: how many bits its records begin with, and the forms they may have.
struct Block {
    width: u32,
    forms: Vec<Form>,
}

enum Item {
    End,
    /// Of this kind, with records that begin with so many bits, and so many words long from here on.
    Block { kind: u64, width: u32, words: usize },
    /// The code of a record; its numbers are where they were asked for.
    Record(u64),
    Form(Form),
}

impl Block {
    fn next(&self, bits: &mut Bits, numbers: &mut Vec<u64>) -> Result<Item, Why> {
        let most = 8 * bits.of.len() as u64;
        match bits.take(self.width)? {
            0 => {
                bits.to_whole_words();
                Ok(Item::End)
            }
            1 => {
                let (kind, width) = (bits.number(8)?, bits.number(4)? as u32);
                bits.to_whole_words();
                let words = bits.take(32)? as usize;
                let there = (most as usize).saturating_sub(bits.at) / 32;
                if (2..=32).contains(&width) && words <= there { Ok(Item::Block { kind, width, words }) } else { Err(SHORT) }
            }
            2 => {
                let count = bits.number(5)?;
                let mut form = Vec::new();
                for _ in 0..count {
                    form.push(match bits.take(1)? {
                        1 => Part::Always(bits.number(8)?),
                        _ => match bits.take(3)? {
                            1 => Part::Bits(bits.number(5)?.try_into().map_err(|_| OTHER)?),
                            // (Parts of one bit would never end.)
                            2 => Part::Number(bits.number(5)?.try_into().ok().filter(|n| (2..=32).contains(n)).ok_or(OTHER)?),
                            3 => Part::Row,
                            // A letter.
                            4 => Part::Bits(6),
                            _ => return Err(OTHER),
                        },
                    });
                }
                Ok(Item::Form(form.into()))
            }
            PLAIN => {
                let code = bits.number(NUMBER)?;
                let count = bits.number(NUMBER)?;
                if count > most {
                    return Err(SHORT);
                }
                numbers.clear();
                for _ in 0..count {
                    numbers.push(bits.number(NUMBER)?);
                }
                Ok(Item::Record(code))
            }
            n => {
                let form = self.forms.get(n as usize - 4).ok_or(OTHER)?;
                let one = |part: Part, bits: &mut Bits| match part {
                    Part::Always(value) => Ok(value),
                    Part::Bits(n) => bits.take(n),
                    Part::Number(n) => bits.number(n),
                    Part::Row => Err(OTHER),
                };
                let mut parts = form.iter().copied();
                let code = one(parts.next().ok_or(OTHER)?, bits)?;
                numbers.clear();
                while let Some(part) = parts.next() {
                    if let Part::Row = part {
                        let each = parts.next().ok_or(OTHER)?;
                        let count = bits.number(6)?;
                        if count > most {
                            return Err(SHORT);
                        }
                        for _ in 0..count {
                            numbers.push(one(each, bits)?);
                        }
                    } else {
                        numbers.push(one(part, bits)?);
                    }
                }
                Ok(Item::Record(code))
            }
        }
    }

    /// Goes through its records. (None of those looked into has a block within it that is of use.)
    fn each(mut self, bits: &mut Bits, of: &mut dyn FnMut(u64, &[u64]) -> Result<(), Why>) -> Result<(), Why> {
        let mut numbers = Vec::new();
        loop {
            match self.next(bits, &mut numbers)? {
                Item::End => return Ok(()),
                Item::Record(code) => of(code, &numbers)?,
                Item::Form(form) => self.forms.push(form),
                Item::Block { .. } => return Err(OTHER),
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Type {
    Void,
    /// What it gives, and how many values it takes.
    Function(u64, usize),
    /// 32 bits.
    Word,
    /// Yes or no.
    Truth,
    /// Of this type is the first of its parts.
    Group(u64),
    Other,
}

#[derive(Clone, Copy)]
enum Constant {
    Number(u64),
    /// Four others, or two, by their numbers among the values.
    Four([u64; 4]),
    Two([u64; 2]),
    Other,
}

/// What of a module its code leans on.
#[derive(Default)]
struct Module {
    /// The forms records of a kind of block may have from the start.
    forms: HashMap<u64, Vec<Form>>,
    types: Vec<Type>,
    /// The first values: of each function its type, none for a variable.
    functions: Vec<Option<u64>>,
    /// The next ones: the module's, then the function's.
    constants: Vec<Constant>,
}

impl Module {
    fn block(&self, kind: u64, width: u32) -> Block {
        Block { width, forms: self.forms.get(&kind).cloned().unwrap_or_default() }
    }

    fn constant(&self, value: usize) -> Option<Constant> {
        self.constants.get(value.checked_sub(self.functions.len())?).copied()
    }

    fn number(&self, value: usize) -> Option<u64> {
        match self.constant(value)? {
            Constant::Number(n) => Some(n),
            _ => None,
        }
    }

    fn read_forms(&mut self, bits: &mut Bits, width: u32) -> Result<(), Why> {
        let (block, mut numbers, mut of) = (self.block(FORMS, width), Vec::new(), None);
        loop {
            match block.next(bits, &mut numbers)? {
                Item::End => return Ok(()),
                // For which kind of block those are that follow.
                Item::Record(1) => of = numbers.first().copied(),
                Item::Record(_) => {}
                Item::Form(form) => self.forms.entry(of.ok_or(OTHER)?).or_default().push(form),
                Item::Block { .. } => return Err(OTHER),
            }
        }
    }

    fn read_types(&mut self, bits: &mut Bits, width: u32) -> Result<(), Why> {
        self.block(TYPES, width).each(bits, &mut |code, numbers| {
            self.types.push(match (code, numbers) {
                // How many there are, and the name of the next.
                (1 | 19, _) => return Ok(()),
                (2, _) => Type::Void,
                (7, [32]) => Type::Word,
                (7, [1]) => Type::Truth,
                (18 | 20, [_, first, ..]) => Type::Group(*first),
                (21, [0, gives, takes @ ..]) => Type::Function(*gives, takes.len()),
                _ => Type::Other,
            });
            Ok(())
        })
    }

    fn read_constants(&mut self, bits: &mut Bits, width: u32) -> Result<(), Why> {
        self.block(CONSTANTS, width).each(bits, &mut |code, numbers| {
            self.constants.push(match (code, numbers) {
                // The type of those that follow.
                (1, _) => return Ok(()),
                (2, _) => Constant::Number(0),
                // (The sign is the lowest bit. None that matters here has one.)
                (4, [n]) if n & 1 == 0 => Constant::Number(n >> 1),
                (7, &[a, b, c, d]) => Constant::Four([a, b, c, d]),
                (7, &[a, b]) => Constant::Two([a, b]),
                _ => Constant::Other,
            });
            Ok(())
        })
    }
}

/// A step: its code, where its numbers are among all steps', which of them name values (a bit each, see [`named`]), and how many values there are before it.
struct Step {
    code: u64,
    numbers: Range<usize>,
    named: u64,
    before: usize,
}

/// Which of a step's numbers name values by how far back they are, a bit each. (Not for a [`PHI`].)
///
/// A value that is still to come is so far "back" that the number goes round 32 bits, and its type may stand behind it.
fn named(code: u64, numbers: &[u64], before: usize) -> Result<u64, Why> {
    let mut all = 0;
    let mut at = match code {
        CALL => 3,
        PLACE => 2,
        SWITCH => 1,
        BRANCH if numbers.len() > 1 => 2,
        _ => 0,
    };
    let mut value = |typed: bool| {
        let n = *numbers.get(at).ok_or(OTHER)?;
        all |= 1u64.checked_shl(at as u32).ok_or(OTHER)?;
        at += if typed && !(1..=before as u64).contains(&n) { 2 } else { 1 };
        Ok(at)
    };
    // Behind the values stand so many numbers more.
    let rest = match code {
        BINARY | COMPARE => {
            value(true)?;
            value(false)?;
            1..3
        }
        CAST => {
            value(true)?;
            2..3
        }
        EXTRACT => {
            value(true)?;
            1..usize::MAX
        }
        SELECT => {
            value(true)?;
            value(false)?;
            value(true)?;
            0..1
        }
        LOAD => {
            value(true)?;
            3..4
        }
        STORE => {
            value(true)?;
            value(true)?;
            2..3
        }
        ATOMIC => {
            value(true)?;
            value(false)?;
            4..5
        }
        EXCHANGE => {
            value(true)?;
            value(true)?;
            value(false)?;
            5..6
        }
        CALL => {
            let mut next = value(true)?;
            while next < numbers.len() {
                next = value(false)?;
            }
            0..1
        }
        PLACE => {
            while value(true)? < numbers.len() {}
            0..1
        }
        // (Its cases are constants, and named by their numbers.)
        SWITCH => {
            value(false)?;
            1..usize::MAX
        }
        BRANCH if numbers.len() > 1 => {
            value(false)?;
            0..1
        }
        BRANCH => 1..2,
        RETURN => 0..1,
        // Its size is a constant, too.
        ROOM => 4..5,
        _ => return Err(OTHER),
    };
    if numbers.len().checked_sub(at).is_some_and(|n| rest.contains(&n)) { Ok(all) } else { Err(OTHER) }
}

/// The values a step reads, each by where it stands among the step's numbers.
fn values(body: &Body, at: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    let step = &body.steps[at];
    let phi = step.code == PHI;
    body.numbers[step.numbers.clone()].iter().enumerate().filter_map(move |(i, &n)| match phi {
        // (A sign is the lowest bit here. Between its values stand the parts of the code they come from.)
        true if i % 2 == 0 => None,
        true if n & 1 == 0 => Some((i, step.before.wrapping_sub((n >> 1) as usize))),
        true => Some((i, step.before + (n >> 1) as usize)),
        false => (i < 64 && step.named >> i & 1 != 0).then(|| (i, (step.before as u32).wrapping_sub(n as u32) as usize)),
    })
}

/// A constant buffer's handle: the space and the register it is declared at, the step that makes it, and the one that says what it is.
#[derive(Clone, Copy)]
struct Buffer {
    space: u64,
    register: u64,
    made: usize,
    said: usize,
}

/// A read of a program's own words at a row written in the code.
struct Own {
    step: usize,
    /// The value that is the row, and the number it is.
    row: (usize, u64),
    /// Something else than the nought is taken of it.
    others: bool,
}

/// What a word is read by, for one more read of it: the buffer, the step that reads it, which of the four it reads is the word, and the type of a word.
#[derive(Clone, Copy)]
struct Example {
    buffer: Buffer,
    step: usize,
    word: u64,
    kind: u64,
}

/// The code of a program and what it reads of constants.
#[derive(Default)]
struct Body {
    steps: Vec<Step>,
    numbers: Vec<u64>,
    /// The values that are the tool's nought, rising.
    noughts: Vec<usize>,
    /// Steps that read constants at a row written in the code, rising, with the value that is the row.
    reads: Vec<(usize, usize)>,
    /// A read at such a row: of the tool's nought, if there is one.
    example: Option<Example>,
    /// The function's own constants: the width of the block, and where it is in the code.
    constants: Option<(u32, Range<usize>)>,
    /// What is noted of single steps: records that begin with the step's number, not counting [`BLOCKS`].
    attached: Option<(u32, Vec<Vec<u64>>)>,
}

/// Where a handle and a row stand among the numbers of a call: behind three of the call's own, the function and the function's number.
const HANDLE: usize = 5;
const ROW: usize = 6;

impl Body {
    /// `nought`: which of a program's own words the tool's is.
    fn read(module: &mut Module, bits: &mut Bits, width: u32, words: usize, nought: Option<u32>) -> Result<Body, Why> {
        // (As many as there mostly are: a step takes 32 bits or more, and each of its numbers six or so.)
        let mut body = Body { steps: Vec::with_capacity(words), numbers: Vec::with_capacity(4 * words), ..Body::default() };
        let mut block = module.block(FUNCTION, width);
        let mut numbers = Vec::new();
        let mut before = 0;
        // Each by its value, rising.
        let mut buffers: Vec<(usize, Buffer)> = Vec::new();
        let buffer_of = |all: &[(usize, Buffer)], value: usize| all.binary_search_by_key(&value, |b| b.0).ok().map(|i| all[i].1);
        // ... by the value that is what was read.
        let mut own: Vec<(usize, Own, Option<Example>)> = Vec::new();
        let mut any = None;
        loop {
            let code = match block.next(bits, &mut numbers)? {
                Item::End => break,
                Item::Form(form) => {
                    block.forms.push(form);
                    continue;
                }
                Item::Block { kind: CONSTANTS, width, words } if body.steps.len() == 1 && body.constants.is_none() => {
                    let from = bits.at / 8;
                    module.read_constants(bits, width)?;
                    body.constants = Some((width, from..from + 4 * words));
                    continue;
                }
                Item::Block { kind: ATTACHED, width, .. } if body.attached.is_none() => {
                    let mut records = Vec::new();
                    module.block(ATTACHED, width).each(bits, &mut |code, numbers| {
                        // (An even number of them would be of the function as a whole.)
                        records.push(numbers.to_vec());
                        if code == 11 && numbers.len() % 2 == 1 { Ok(()) } else { Err(OTHER) }
                    })?;
                    body.attached = Some((width, records));
                    continue;
                }
                Item::Block { .. } => return Err(OTHER),
                Item::Record(code) => code,
            };
            if body.steps.len() == 1 {
                before = module.functions.len() + module.constants.len();
            }
            let at = body.steps.len();
            let from = body.numbers.len();
            let named = match code {
                BLOCKS if at == 0 && numbers.len() == 1 => 0,
                _ if at == 0 || body.attached.is_some() => return Err(OTHER),
                PHI if numbers.len() % 2 == 1 => 0,
                _ => named(code, &numbers, before)?,
            };
            body.numbers.extend_from_slice(&numbers);
            body.steps.push(Step { code, numbers: from..body.numbers.len(), named, before });
            if at == 0 {
                continue;
            }
            // (None is one that is still to come.)
            let value = |at: usize| numbers.get(at).and_then(|&n| before.checked_sub(usize::try_from(n).ok()?)).filter(|&v| v < before);
            match code {
                RETURN | BRANCH | SWITCH | STORE => continue,
                EXTRACT => {
                    if let Some((_, read, example)) = value(0).and_then(|v| own.binary_search_by_key(&v, |o| o.0).ok()).map(|i| &mut own[i]) {
                        if nought.is_some_and(|word| u64::from(word) == 4 * read.row.1 + numbers[1]) {
                            body.noughts.push(before);
                            body.example = body.example.or(example.map(|e| Example { word: numbers[1], ..e }));
                        } else {
                            read.others = true;
                        }
                    }
                }
                CALL => {
                    // (Bit 15: the function's type stands with it.)
                    let gives = match module.types.get(numbers[2] as usize) {
                        Some(&Type::Function(gives, takes)) if numbers[1] >> 15 & 1 != 0 && numbers.len() == 4 + takes => gives,
                        _ => return Err(OTHER),
                    };
                    let function = value(3).and_then(|v| module.functions.get(v).copied().flatten());
                    let argument = |i: usize| value(4 + i);
                    match function.and_then(|_| module.number(argument(0)?)) {
                        Some(CREATE_HANDLE) => {
                            if let Some(Constant::Four(of)) = argument(1).and_then(|v| module.constant(v)) {
                                let [first, last, space, class] = of.map(|value| module.number(value as usize));
                                if let (true, true, Some(register), Some(space)) = (class == Some(CONSTANT_BUFFER), first == last, first, space) {
                                    buffers.push((before, Buffer { space, register, made: at, said: at }));
                                }
                            }
                        }
                        Some(ANNOTATE_HANDLE) => {
                            if let Some(of) = argument(1).and_then(|v| buffer_of(&buffers, v)) {
                                buffers.push((before, Buffer { said: at, ..of }));
                            }
                        }
                        Some(LOAD_CONSTANTS) if numbers.len() == ROW + 1 => {
                            let buffer = argument(1).and_then(|v| buffer_of(&buffers, v));
                            let row = argument(2).and_then(|v| Some((v, module.number(v)?)));
                            if let (Some(buffer), Some(row)) = (buffer, row) {
                                let words = match module.types.get(gives as usize) {
                                    Some(&Type::Group(kind)) if matches!(module.types.get(kind as usize), Some(Type::Word)) => Some(kind),
                                    _ => None,
                                };
                                let example = words.map(|kind| Example { buffer, step: at, word: 0, kind });
                                let known = match (buffer.space, buffer.register) {
                                    (WORDS_SPACE, 0) => {
                                        own.push((before, Own { step: at, row, others: false }, example));
                                        true
                                    }
                                    (ADDRESS_SPACE, TAKEN_OUT..) => {
                                        body.reads.push((at, row.0));
                                        true
                                    }
                                    _ => false,
                                };
                                any = any.or(example.filter(|_| known));
                            }
                        }
                        _ => {}
                    }
                    if let Some(Type::Void) = module.types.get(gives as usize) {
                        continue;
                    }
                }
                _ => {}
            }
            before += 1;
        }
        body.reads.extend(own.iter().filter(|(_, read, _)| read.others).map(|(_, read, _)| (read.step, read.row.0)));
        body.reads.sort_unstable();
        body.example = body.example.or(any);
        Ok(body)
    }

    /// The steps that come before all others: a nought of the program's own, and what is `rows` added to it. The first values are the nought, and the sums.
    fn new(&self, base: usize, rows: &[usize]) -> Result<New, Why> {
        let of = self.example.ok_or("it has no read to go by")?;
        let mut new = New { base, steps: Vec::new(), nought: 0, sums: 0 };
        let made = new.like(self, of.buffer.made, None)?;
        // (What has not been said of a buffer need not be.)
        let handle = if of.buffer.said == of.buffer.made { made } else { new.like(self, of.buffer.said, Some(made))? };
        let read = new.like(self, of.step, Some(handle))?;
        let word = new.step(EXTRACT, &[read as u64, of.word], 0..1);
        // Where word * word ^ word is 434 the word counts, else it is nought. That is so for 0x6e59_3c4b and 0x7ffa_a956 and nothing else. (No compiler solves
        // that. If it knew the numbers, it could read at two rows it knows and take one of what comes.)
        let square = new.step(BINARY, &[word as u64, word as u64, MULTIPLIES], 0..2);
        let mixed = new.step(BINARY, &[square as u64, word as u64, DIFFERS], 0..2);
        // (A number every program with a buffer has: which function made the handle. Twice that.)
        let half = self.steps[of.buffer.made].before - self.numbers[self.steps[of.buffer.made].numbers.start + 4] as usize;
        let certain = new.step(BINARY, &[half as u64, half as u64, ADDS], 0..2);
        let same = new.step(COMPARE, &[mixed as u64, certain as u64, EQUALS], 0..2);
        let all = new.step(CAST, &[same as u64, of.kind, SPREADS_THE_SIGN], 0..1);
        new.nought = new.step(BINARY, &[word as u64, all as u64, ANDS], 0..2);
        new.sums = new.nought + 1;
        for &row in rows {
            new.step(BINARY, &[new.nought as u64, row as u64, ADDS], 0..2);
        }
        Ok(new)
    }

    /// The code once more with those steps and what they give in it: what stands in the function's block. `code`: where it was read.
    fn write(&self, code: &[u8], width: u32) -> Result<Vec<u32>, Why> {
        let mut rows: Vec<usize> = self.reads.iter().map(|&(_, row)| row).collect();
        rows.sort_unstable();
        rows.dedup();
        // The number of the first value of a step.
        let base = self.steps.get(1).ok_or(OTHER)?.before;
        let new = self.new(base, &rows)?;
        let more = new.steps.len();
        let mut reads = self.reads.iter().peekable();
        let now = |value: usize| match value {
            v if v < base => v,
            v if self.noughts.binary_search(&v).is_ok() => new.nought,
            v => v + more,
        };

        let mut out = Written { words: Vec::with_capacity(self.numbers.len() / 2 + self.steps.len()), ..Written::default() };
        let mut numbers = Vec::new();
        for (at, step) in self.steps.iter().enumerate() {
            let was = &self.numbers[step.numbers.clone()];
            if at == 0 {
                out.record(width, step.code, was.iter().copied());
                if let Some((width_within, at)) = &self.constants {
                    let words = code[at.clone()].as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word));
                    out.block(width, CONSTANTS, *width_within, words);
                }
                new.steps.iter().for_each(|(code, numbers)| out.record(width, *code, numbers.iter().copied()));
                continue;
            }
            numbers.clear();
            numbers.extend_from_slice(was);
            if step.code == PHI {
                // (A sign is the lowest bit here. Between its values stand the parts of the code they come from.)
                for n in numbers.iter_mut().skip(1).step_by(2) {
                    let back = if *n & 1 == 0 { (*n >> 1) as i64 } else { -((*n >> 1) as i64) };
                    let value = usize::try_from(step.before as i64 - back).map_err(|_| OTHER)?;
                    let back = (step.before + more) as i64 - now(value) as i64;
                    *n = back.unsigned_abs() << 1 | u64::from(back < 0);
                }
            } else {
                let mut left = step.named;
                while left != 0 {
                    let i = left.trailing_zeros() as usize;
                    left &= left - 1;
                    let value = (step.before as u32).wrapping_sub(was[i] as u32) as usize;
                    let now = now(value);
                    // (Its type would stand behind it, where none may be when it is no longer still to come.)
                    if value >= step.before && now == new.nought {
                        return Err(OTHER);
                    }
                    numbers[i] = u64::from(((step.before + more) as u32).wrapping_sub(now as u32));
                }
            }
            if let Some((_, row)) = reads.next_if(|(read, _)| *read == at) {
                let sum = new.sums + rows.partition_point(|r| r < row);
                numbers[ROW] = (step.before + more - sum) as u64;
            }
            out.record(width, step.code, numbers.iter().copied());
        }
        if let Some((width_within, records)) = &self.attached {
            let mut within = Written::default();
            for record in records {
                numbers.clear();
                numbers.extend_from_slice(record);
                numbers[0] += more as u64;
                within.record(*width_within, 11, numbers.iter().copied());
            }
            out.block(width, ATTACHED, *width_within, within.end(*width_within).into_iter());
        }
        Ok(out.end(width))
    }
}

/// Steps before a program's own, each of which gives a value.
struct New {
    /// The number of the first of these values.
    base: usize,
    steps: Vec<(u64, Vec<u64>)>,
    /// The nought, and the first of the sums.
    nought: usize,
    sums: usize,
}

impl New {
    /// One more step with these numbers, of which those at `values` are values. The one it gives.
    fn step(&mut self, code: u64, numbers: &[u64], values: Range<usize>) -> usize {
        let own = self.base + self.steps.len();
        let back = |(i, &n): (usize, &u64)| if values.contains(&i) { own as u64 - n } else { n };
        self.steps.push((code, numbers.iter().enumerate().map(back).collect()));
        own
    }

    /// The call at step `at` of `body` once more, with another handle. All else it is given has to be there before the first step.
    fn like(&mut self, body: &Body, at: usize, handle: Option<usize>) -> Result<usize, Why> {
        let step = &body.steps[at];
        let mut numbers = body.numbers[step.numbers.clone()].to_vec();
        for (i, n) in numbers.iter_mut().enumerate().skip(3) {
            *n = match handle {
                Some(handle) if i == HANDLE => handle as u64,
                _ => (step.before as u64).checked_sub(*n).filter(|&value| value < self.base as u64).ok_or("it reads in a way of its own")?,
            };
        }
        Ok(self.step(CALL, &numbers, 3..numbers.len()))
    }
}

/// A program of the pack's, a DXIL container, with every constant read at a row the driver cannot know. `nought`: which of its own words is
/// [`Source::Zero`]. None: it reads no constants, or all of them at rows it works out.
fn unknown(container: &[u8], nought: Option<u32>) -> Result<Option<Vec<u8>>, Why> {
    changed(container, b"the rows unknown", |code| bitcode(code, nought))
}

/// A DXIL container with what `change` makes of its code. None: that has nothing to change. `by`: which change it is.
fn changed(container: &[u8], by: &[u8; 16], change: impl FnOnce(&[u8]) -> Result<Option<Vec<u8>>, Why>) -> Result<Option<Vec<u8>>, Why> {
    let all = Container::parse(container).map_err(|_| "it is no container")?;
    // (Direct3D does not take such a one as it is. With a sum of ours it would, and the driver would get what is damaged.)
    if emit::container_digest(container) != all.digest {
        return Err("it is damaged");
    }
    let part = all.part(FourCC::DXIL).ok_or("it has no code")?;
    let program = DxilProgram::parse(part.data).map_err(|_| "its code does not read")?;
    if all.size != container.len() || !program.prefix.is_empty() || !program.trailer.is_empty() || part.offset + 8 + part.data.len() != all.size {
        return Err(OTHER);
    }
    let Some(code) = change(program.bitcode)? else { return Ok(None) };

    // The code is the last of a container. Before it stand the part's length, how many words the program has, and the length of the code itself.
    let (at, was) = (part.offset, program.bitcode.len());
    let start = container.len() - was;
    let mut out = Vec::with_capacity(start + code.len());
    out.extend_from_slice(&container[..start]);
    out.extend_from_slice(&code);
    let mut say = |at: usize, long: usize| out[at..at + 4].copy_from_slice(&(long as u32).to_le_bytes());
    let head = part.data.len() - was;
    say(at + 4, head + code.len());
    say(at + 8 + 4, (head + code.len()) / 4);
    say(at + 8 + 20, code.len());
    say(24, start + code.len());
    // What names the code for whoever keeps something by it, behind a word of its own: another program's than before. (Nobody works out what it says.)
    if let Some(name) = all.part(FourCC::HASH).filter(|name| name.data.len() == 20) {
        out[name.offset + 8 + 4..][..16].iter_mut().zip(by).for_each(|(b, other)| *b ^= other);
    }
    let sum = emit::container_digest(&out);
    out[4..20].copy_from_slice(&sum);
    Ok(Some(out))
}

/// Where in the code its module begins, and the function that is the program: where that begins, how many words both have, how many bits a record of the
/// function begins with, what is in it, and what of the module that leans on.
struct Read {
    begins: usize,
    words: usize,
    at: usize,
    was: usize,
    width: u32,
    body: Body,
    module: Module,
}

impl Read {
    /// The code once more, with this in the function's block.
    fn with(&self, code: &[u8], new: &[u32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(code.len() + 4 * new.len());
        out.extend_from_slice(&code[..self.at]);
        new.iter().for_each(|word| out.extend_from_slice(&word.to_le_bytes()));
        out.extend_from_slice(&code[self.at + 4 * self.was..]);
        // Each block says in the word before it how long it is.
        let long = |words: usize| (words as u32).to_le_bytes();
        out[self.at - 4..self.at].copy_from_slice(&long(new.len()));
        out[self.begins - 4..self.begins].copy_from_slice(&long(self.words + new.len() - self.was));
        out
    }

    /// The function's constants, with new ones behind them, of 32 bits and then, if `yes`, one that says yes: how wide the block is, and what stands in it.
    fn constants(&self, code: &[u8], new: &[u32], yes: bool) -> Result<(u32, Vec<u32>), Why> {
        let kind = |of: fn(&Type) -> bool| self.module.types.iter().position(of).ok_or(OTHER);
        let mut out = Written::default();
        let (width, at) = self.body.constants.clone().ok_or(OTHER)?;
        let mut bits = Bits { of: &code[..at.end], at: 8 * at.start };
        let (mut block, mut numbers) = (self.module.block(CONSTANTS, width), Vec::new());
        let end = loop {
            let at = bits.at;
            match block.next(&mut bits, &mut numbers)? {
                Item::End => break at,
                Item::Form(form) => block.forms.push(form),
                Item::Record(_) => {}
                Item::Block { .. } => return Err(OTHER),
            }
        };
        bits.at = 8 * at.start;
        while bits.at < end {
            let n = (end - bits.at).min(32) as u32;
            out.put(bits.take(n)?, n);
        }
        // Of which type those are that follow, and the numbers, with the sign as the lowest bit. (Nought has a way of its own, and yes is less than that.)
        out.record(width, 1, [kind(|of| matches!(of, Type::Word))? as u64].into_iter());
        for &n in new {
            match i64::from(n as i32) {
                0 => out.record(width, 2, [].into_iter()),
                n => out.record(width, 4, [n.unsigned_abs() << 1 | u64::from(n < 0)].into_iter()),
            }
        }
        if yes {
            out.record(width, 1, [kind(|of| matches!(of, Type::Truth))? as u64].into_iter());
            out.record(width, 4, [1 << 1 | 1].into_iter());
        }
        Ok((width, out.end(width)))
    }
}

/// Reads the code of a program.
fn read(code: &[u8], nought: Option<u32>) -> Result<Read, Why> {
    // (Behind four bytes that say what it is.)
    let mut bits = Bits { of: code, at: 32 };
    let mut numbers = Vec::new();
    let outside = Block { width: 2, forms: Vec::new() };
    let Item::Block { kind: MODULE, width, words } = outside.next(&mut bits, &mut numbers)? else { return Err(OTHER) };
    let begins = bits.at / 8;
    if begins + 4 * words != code.len() {
        return Err(OTHER);
    }
    let mut module = Module::default();
    let mut block = Block { width, forms: Vec::new() };
    let mut found = None;
    loop {
        match block.next(&mut bits, &mut numbers)? {
            Item::End => break,
            Item::Form(form) => block.forms.push(form),
            // Variables, and functions, of which the one with a body is the program. (Behind the constants they would be counted otherwise.)
            Item::Record(7 | 8) if !module.constants.is_empty() => return Err(OTHER),
            Item::Record(7) => module.functions.push(None),
            Item::Record(8) => match numbers[..] {
                [of, _, declared, ..] if declared != 0 || matches!(module.types.get(of as usize), Some(Type::Function(_, 0))) => module.functions.push(Some(of)),
                _ => return Err(OTHER),
            },
            Item::Record(_) => {}
            Item::Block { kind, width, words } => {
                let from = bits.at;
                match kind {
                    FORMS => module.read_forms(&mut bits, width)?,
                    TYPES => module.read_types(&mut bits, width)?,
                    CONSTANTS if found.is_none() => module.read_constants(&mut bits, width)?,
                    FUNCTION if found.is_none() => found = Some((from / 8, words, width, Body::read(&mut module, &mut bits, width, words, nought)?)),
                    CONSTANTS | FUNCTION => return Err(OTHER),
                    _ => bits.at = from + 32 * words,
                }
                if bits.at != from + 32 * words {
                    return Err(OTHER);
                }
            }
        }
    }
    let (at, was, width, body) = found.ok_or("it has no code")?;
    Ok(Read { begins, words, at, was, width, body, module })
}

/// [`unknown`] for the code alone.
fn bitcode(code: &[u8], nought: Option<u32>) -> Result<Option<Vec<u8>>, Why> {
    let read = read(code, nought)?;
    if read.body.reads.is_empty() && read.body.noughts.is_empty() {
        return Ok(None);
    }
    let new = read.body.write(code, read.width)?;
    Ok(Some(read.with(code, &new)))
}

#[cfg(test)]
mod tests {
    use super::super::pipelines::tests::compiled;
    use super::*;

    /// A program's code out of its container.
    pub(super) fn code_of(container: &[u8]) -> &[u8] {
        DxilProgram::parse(Container::parse(container).unwrap().part(FourCC::DXIL).unwrap().data).unwrap().bitcode
    }

    /// How often it reads at a row written in the code. The tool's nought is not counted.
    fn known(container: &[u8], nought: Option<u32>) -> usize {
        read(code_of(container), nought).unwrap().body.reads.len()
    }

    /// ... of a program that has been here: not counting the word its nought is made of (the third step, or the second).
    fn left(container: &[u8], nought: Option<u32>) -> usize {
        read(code_of(container), nought).unwrap().body.reads.iter().filter(|(step, _)| *step > 3).count()
    }

    /// Reads its own words 1 and 7, and constants at two rows that stand in the code and at one it works out. Word 4 is the tool's nought.
    const READS: &str = "cbuffer Words : register(b0) { uint4 w[3]; }; cbuffer Taken : register(b128, space1) { float4 c[64]; };
        float4 main(float4 at : SV_Position) : SV_Target {
            const uint nought = w[1].x;
            float4 sum = c[2] + c[5] * asfloat(w[nought].y);
            for (uint i = 0; i < w[1].w; ++i) sum += c[nought + i] * (sum.x > at.x ? c[2].w : c[7].y);
            return sum;
        }";

    #[test]
    fn numbers_are_read_as_they_are_written() {
        let all = [(0, 4), (7, 4), (8, 4), (63, 6), (32, 6), (0x1234_5678, 6), (u64::from(u32::MAX), 6), (u64::from(u32::MAX), 8), (1, 32)];
        let mut out = Written::default();
        for (value, bits) in all {
            out.number(value, bits);
            out.put(value & 7, 3);
        }
        out.record(5, 34, [1, 0, u64::from(u32::MAX)].into_iter());
        let bytes: Vec<u8> = out.end(2).iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut back = Bits { of: &bytes, at: 0 };
        for (value, bits) in all {
            assert_eq!((back.number(bits), back.take(3)), (Ok(value), Ok(value & 7)));
        }
        let (mut numbers, block) = (Vec::new(), Block { width: 5, forms: Vec::new() });
        assert!(matches!(block.next(&mut back, &mut numbers), Ok(Item::Record(34))));
        assert_eq!((numbers, back.take(2)), (vec![1, 0, u64::from(u32::MAX)], Ok(0)));
        back.to_whole_words();
        assert_eq!((back.at, back.take(1)), (8 * bytes.len(), Err(SHORT)));
    }

    /// Whatever stands in the code goes; what the program works out, and all else of it, stays.
    #[test]
    fn no_row_of_a_constant_is_left_in_the_code() {
        let Some(program) = compiled("ps_6_6", READS) else { return };
        for nought in [Some(4), None] {
            // (Rows 2, 5 and 7, and one of its own words; some twice, as the compiler likes it.)
            assert!((4..=7).contains(&known(&program, nought)), "{}", known(&program, nought));
            let new = unknown(&program, nought).unwrap().expect("another form");
            assert_eq!((left(&new, nought), known(&new, Some(4))), (0, 0));
            // The container says how long it is and what sum it has; every part but the code is as it was.
            let (was, now) = (Container::parse(&program).unwrap(), Container::parse(&new).unwrap());
            assert_eq!((now.size, &new[4..20]), (new.len(), &emit::container_digest(&new)[..]));
            assert_ne!(new[4..20], program[4..20]);
            for name in [FourCC(*b"ISG1"), FourCC(*b"OSG1"), FourCC(*b"PSV0")] {
                assert_eq!(was.part(name).map(|p| p.data), now.part(name).map(|p| p.data));
            }
            assert_ne!(was.part(FourCC::HASH).map(|p| p.data), now.part(FourCC::HASH).map(|p| p.data));
            // One step more for each row, and those that make the nought; the same steps behind them.
            let [was, now] = [&program, &new].map(|p| read(code_of(p), nought).unwrap().body);
            let codes = |body: &Body, from: usize| body.steps[from..].iter().map(|s| s.code).collect::<Vec<_>>();
            let more = now.steps.len() - was.steps.len();
            assert_eq!(codes(&was, 1), codes(&now, 1 + more));
            assert!((11..=16).contains(&more), "{more}");
        }
        // Nothing to do for a program without constants.
        let plain = compiled("ps_6_6", "float4 main(float4 at : SV_Position) : SV_Target { return at; }").unwrap();
        assert_eq!(unknown(&plain, None), Ok(None));
    }

    /// The pack is some 800 MB on somebody's disk. A program with a fault in it stays as it is, for the card to refuse; and if its sum should fit all the
    /// same, it brings a reason or another program with a fault, and nothing worse.
    #[test]
    fn a_damaged_program_harms_nobody() {
        let Some(program) = compiled("ps_6_6", READS) else { return };
        let (mut refused, mut n) = (0, 0x9e37_79b9_7f4a_7c15_u64);
        for i in 0..600 {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            let mut code = program.clone();
            let at = n as usize % code.len();
            match i % 3 {
                0 => code.truncate(at),
                1 => code[at] ^= 1 << (n >> 40 & 7),
                _ => code[at..].iter_mut().take(4).for_each(|b| *b = (n >> 48) as u8),
            }
            assert!(code == program || unknown(&code, Some(4)).is_err());
            if code.len() >= 20 {
                let sum = emit::container_digest(&code);
                code[4..20].copy_from_slice(&sum);
            }
            refused += u32::from(unknown(&code, Some(4)).is_err());
        }
        assert!(refused > 200, "{refused}");
        assert!(unknown(&[], None).is_err() && unknown(b"DXBC", None).is_err());
    }

    /// Over the game's own (`HUSTLER_TEST_PROGRAMS`: a folder with `<hash>.<stage>.<form>.dxil` and the binding data beside each as `.bind`).
    #[test]
    #[ignore = "needs a folder of the pack's programs"]
    fn every_program_of_a_folder_has_a_steady_form() {
        let folder = std::path::PathBuf::from(std::env::var_os("HUSTLER_TEST_PROGRAMS").expect("a folder"));
        let (mut made, mut none, mut took) = (0, 0, std::time::Duration::ZERO);
        for file in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "dxil")) {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            if name.contains(".compute.") {
                continue;
            }
            let code = std::fs::read(&file).unwrap();
            // (A joined form has none beside it.)
            let bindings = std::fs::read(file.with_extension("bind")).ok().and_then(|b| Bindings::read(&b).ok());
            let nought = bindings.and_then(|b| b.words.iter().find(|w| w.1 == Source::Zero).map(|w| w.0));
            let began = std::time::Instant::now();
            let new = unknown(&code, nought).unwrap_or_else(|why| panic!("{name}: {why}"));
            took += began.elapsed();
            match new {
                Some(new) => {
                    assert_eq!(left(&new, nought), 0, "{name}");
                    made += 1;
                }
                None => {
                    assert_eq!(known(&code, nought), 0, "{name}");
                    none += 1;
                }
            }
        }
        println!("{made} have another form, {none} need none; {took:?}");
        assert!(made > 0);
    }
}
