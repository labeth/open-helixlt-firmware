// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What waits for a DSP: messages, and library items that are read from the drive while they
//! are sent, so that no item is ever in memory as a whole.
//!
//! A DSP keeps items in two banks. A new graph takes the bank that lacks the least of its
//! items; when they do not fit beside what is there, the bank that the playing graph does not
//! use is emptied first. That bank also takes the items of the preset that is likely to come
//! next, while nothing else is to be sent.
//!
//! The data of a preset can take long. What is played meanwhile is for the graph that plays: it has
//! a queue of its own, which goes first.
use super::graph::{TAG_ACK, TAG_PIECE, TAG_RES};
use super::want::{Source, Want, CHUNK};
use super::wire::{op, Msg};
use crate::files::Files;
use crate::preset::ItemId;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

/// Memory of one bank, words, and the resources it holds.
pub const BANK_WORDS: u32 = 512 * 1024;
pub const BANK_SLOTS: usize = 32;
/// Messages waiting for a DSP beyond which notes and knob movements are dropped.
const MAX_WAITING: usize = 2048;

/// Pieces of data for each one that asks for an answer, and the answers waited for at most: the
/// DSP keeps what it has not worked on yet, and when that memory is full, notes wait too.
const PIECES: u32 = 32;
const ANSWERS: u32 = 2;

/// The pieces of data on their way.
#[derive(Debug, Default)]
struct Flow {
    sent: u32,
    /// Answers the DSP owes.
    owed: u32,
}

impl Flow {
    /// Whether the next piece has to wait for an answer.
    // TRLC-LINKS: REQ-FW-287
    fn is_full(&self) -> bool {
        self.owed >= ANSWERS && self.sent.is_multiple_of(PIECES)
    }
    /// Count a piece of a resource; some ask for an answer.
    // TRLC-LINKS: REQ-FW-287
    fn count(&mut self, m: &mut Msg) {
        if self.sent.is_multiple_of(PIECES) {
            m.operands[0] = TAG_ACK | TAG_RES | TAG_PIECE | m.operands[1];
            self.owed += 1;
        }
        self.sent = self.sent.wrapping_add(1);
    }
}

#[derive(Clone, Debug)]
enum Step {
    Msg(Msg),
    /// Begin of a resource, its data, its end: `next` words are sent, none before the begin.
    Res {
        id: u32,
        source: Source,
        next: Option<u32>,
    },
    /// Free a resource; waits until the graph sent last is live.
    Free(u32),
}

/// A resource of a bank: its item (none when its transfer was given up) and its size.
#[derive(Debug, Clone, Copy, Default)]
struct Kept {
    item: Option<ItemId>,
    words: u32,
}

/// The items in one bank; the place in the list is the resource's slot.
#[derive(Debug, Default)]
struct Bank(Vec<Kept>);

impl Bank {
    // TRLC-LINKS: REQ-FW-260
    fn slot(&self, item: &ItemId) -> Option<usize> {
        self.0.iter().position(|k| k.item == Some(*item))
    }
    /// Words of `wants` that are not here, or none when they do not fit beside the rest.
    // TRLC-LINKS: REQ-FW-260
    fn lacks(&self, wants: &[Want]) -> Option<u32> {
        let new = wants.iter().filter(|w| self.slot(&w.item).is_none());
        let used: u32 = self.0.iter().map(|k| k.words).sum();
        let added: u32 = new.clone().map(room).sum();
        let fits = used + added <= BANK_WORDS && self.0.len() + new.count() <= BANK_SLOTS;
        fits.then_some(added)
    }
}

/// Words that an item takes in a bank: the DSP begins each at an even address.
// TRLC-LINKS: REQ-FW-263
fn room(w: &Want) -> u32 {
    w.words.next_multiple_of(2)
}

/// The queue and the resource banks of one DSP.
#[derive(Debug, Default)]
pub struct Port {
    /// Messages for the graph that plays while the next one waits in `queue`.
    live: VecDeque<Msg>,
    queue: VecDeque<Step>,
    /// Transfers for the preset that may come next.
    ahead: VecDeque<Step>,
    /// Resources that are sent and that the DSP has not confirmed.
    coming: Vec<u32>,
    flow: Flow,
    front: Option<Msg>,
    banks: [Bank; 2],
    /// The bank of the graph sent or waiting to be sent.
    bank: usize,
    /// The bank of the graph that plays, or whose end is the next to be sent.
    playing: usize,
    /// Graphs sent to their end that the DSP has not said to play: it does so once for each, in their order.
    unsettled: u32,
    /// The DSP refused the end of the graph sent last: nothing plays.
    is_refused: bool,
    pub dropped: u32,
}

/// The place of the first message `op` in a queue.
// TRLC-LINKS: REQ-FW-401
fn find(queue: &VecDeque<Step>, op: u8) -> Option<usize> {
    let is_it = |s: &Step| matches!(s, Step::Msg(m) if m.op == op);
    queue.iter().position(is_it)
}

/// Whether `new` makes `old` needless while nothing sounds that heard it: the same control, bend or knob.
// TRLC-LINKS: REQ-FW-401
fn replaces(new: &Msg, old: &Msg) -> bool {
    let what = match new.op {
        op::CONTROL => 1..3,
        op::PITCHBEND | op::PARAM_SET => 1..2,
        _ => return false,
    };
    (new.op, new.target) == (old.op, old.target)
        && new.operands.get(what.clone()) == old.operands.get(what)
}

/// Whether `wants` fit an empty bank.
// TRLC-LINKS: REQ-FW-263
pub fn check(wants: &[Want]) -> Result<(), String> {
    let lacks = Bank::default().lacks(wants);
    lacks.map_or(
        Err("Too much sound data for a processor".into()),
        |_| Ok(()),
    )
}

impl Port {
    /// The DSP has started: it knows nothing.
    // TRLC-LINKS: REQ-FW-051
    pub fn reset(&mut self) {
        *self = Port {
            dropped: self.dropped,
            ..Port::default()
        };
    }

    /// Every message goes this way. One with a value that is no finite number is dropped: the DSP keeps what
    /// it has.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-476
    pub fn send(&mut self, m: Msg) {
        if m.is_finite() {
            self.queue.push_back(Step::Msg(m));
        } else {
            self.dropped = self.dropped.wrapping_add(1);
        }
    }
    /// Whether no message is on its way out, so that the next one can go ahead of all that wait.
    // TRLC-LINKS: REQ-FW-394
    pub fn is_free(&self) -> bool {
        self.front.is_none()
    }
    /// A message ahead of all that wait; only while [`Port::is_free`].
    // TRLC-LINKS: REQ-FW-394
    pub fn send_now(&mut self, m: Msg) {
        self.front = Some(m);
    }
    /// A note or a knob movement: dropped when the DSP is far behind. A restarted DSP gets the
    /// whole preset again, so nothing is lost for good.
    // TRLC-LINKS: REQ-FW-010
    pub fn send_live(&mut self, m: Msg) {
        if self.is_full() {
            self.dropped = self.dropped.wrapping_add(1);
        } else if self.keeps_graph() {
            self.send_state(m);
        } else {
            self.send(m);
        }
    }
    // TRLC-LINKS: REQ-FW-010
    pub fn is_full(&self) -> bool {
        self.queue.len().max(self.live.len()) >= MAX_WAITING
    }

    /// Whether a whole graph waits, so that the one before still plays.
    // TRLC-LINKS: REQ-FW-401
    pub fn keeps_graph(&self) -> bool {
        find(&self.queue, op::GRAPH_BEGIN).is_some()
    }

    /// A message for what plays: it goes before the data and the graph that wait.
    // TRLC-LINKS: REQ-FW-401
    pub fn send_first(&mut self, m: Msg) {
        self.live.push_back(m);
    }

    /// Before an end of notes, which is never dropped: when the DSP is far behind, the same one that
    /// waits already goes, so that there are few of them.
    // TRLC-LINKS: REQ-FW-401
    pub fn make_room(&mut self, m: &Msg) {
        if self.is_full() {
            self.live.retain(|old| old != m);
            self.queue
                .retain(|s| !matches!(s, Step::Msg(old) if old == m));
        }
    }

    /// The state of a control for the graph that waits: only the last one counts there.
    // TRLC-LINKS: REQ-FW-401
    pub fn send_state(&mut self, m: Msg) {
        let end = find(&self.queue, op::GRAPH_END).map_or(0, |i| i + 1);
        let same = |s: &Step| matches!(s, Step::Msg(old) if replaces(&m, old));
        if let Some(i) = self.queue.iter().skip(end).position(same) {
            self.queue.remove(end + i);
        }
        self.send(m);
    }

    /// Tempo and place for what plays; the engine fills them in when this is sent, so that one is enough.
    // TRLC-LINKS: REQ-FW-402
    pub fn send_transport(&mut self, m: Msg) {
        if self.keeps_graph() {
            self.live.retain(|old| old.op != op::TRANSPORT);
            return self.send_first(m);
        }
        let is_old = |s: &Step| matches!(s, Step::Msg(old) if old.op == op::TRANSPORT);
        self.queue.retain(|s| !is_old(s));
        self.send(m);
    }

    /// Before a new graph: notes, controls and the like for what plays go out, as it may play on for long. All
    /// of a graph that still waits is void.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-401, REQ-FW-455
    fn drop_graph(&mut self) {
        let is_void = self.keeps_graph() || find(&self.queue, op::GRAPH_END).is_some();
        for s in core::mem::take(&mut self.queue) {
            match s {
                Step::Msg(m) if !is_void => self.live.push_back(m),
                Step::Msg(_) => {}
                _ => self.queue.push_back(s),
            }
        }
    }

    /// Make room for a new graph: messages of one that still waits are void.
    /// Returns the resource ids for `wants`, whose data is queued as far as it is missing.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-264
    pub fn provide(&mut self, wants: &[Want]) -> Vec<(ItemId, u32)> {
        self.drop_graph();
        let lacks = |b: usize| self.banks[b].lacks(wants).map(|n| (n, b));
        let spare = 1 - self.playing;
        let best = [lacks(self.playing), lacks(spare)];
        let best = best.into_iter().flatten().min();
        self.bank = best.map_or(spare, |b| b.1);
        if self.bank == spare {
            self.keep_ahead(wants);
        } else {
            self.forget_ahead();
        }
        if best.is_none() {
            self.queue.retain(|s| !matches!(s, Step::Res { .. }));
            self.queue.extend(empty(&mut self.banks[spare], spare));
        }
        let mut steps = Vec::new();
        let ids = place(&mut self.banks[self.bank], (self.bank, wants), &mut steps);
        self.queue.extend(steps);
        ids
    }

    /// Load the items of the preset that may come next into the bank that does not play, while
    /// there is nothing else to send.
    // TRLC-LINKS: REQ-FW-264
    pub fn provide_ahead(&mut self, wants: &[Want]) {
        let spare = 1 - self.playing;
        if self.bank == spare || check(wants).is_err() {
            return;
        }
        self.forget_ahead();
        if self.banks[spare].lacks(wants).is_none() {
            self.ahead.extend(empty(&mut self.banks[spare], spare));
        }
        let mut steps = Vec::new();
        place(&mut self.banks[spare], (spare, wants), &mut steps);
        self.ahead.extend(steps);
    }

    /// The transfers ahead go on, now for real, as far as they are among `wants`.
    // TRLC-LINKS: REQ-FW-264
    fn keep_ahead(&mut self, wants: &[Want]) {
        let is_wanted = |s: &Step| match s {
            Step::Res { source, .. } => wants.iter().any(|w| w.item == source.want.item),
            Step::Msg(_) | Step::Free(_) => true,
        };
        for s in core::mem::take(&mut self.ahead) {
            if is_wanted(&s) {
                self.queue.push_back(s);
            } else {
                self.give_up(s);
            }
        }
    }

    /// Give up the transfers ahead; what has arrived stays.
    // TRLC-LINKS: REQ-FW-264
    fn forget_ahead(&mut self) {
        let given_up = core::mem::take(&mut self.ahead);
        for s in given_up {
            self.give_up(s);
        }
    }
    // TRLC-LINKS: REQ-FW-264, REQ-FW-284
    fn give_up(&mut self, s: Step) {
        match s {
            Step::Res { id, .. } => self.lost(id),
            // the bank counts as empty: this must still go
            Step::Free(_) => self.queue.push_back(s),
            Step::Msg(_) => {}
        }
    }

    /// Whether the DSP still lacks data of the graph wanted next, as far as it has said.
    // TRLC-LINKS: REQ-FW-283
    pub fn has_transfers(&self) -> bool {
        let is_res = |s: &Step| matches!(s, Step::Res { .. } | Step::Free(_));
        !self.coming.is_empty() || self.queue.iter().any(is_res)
    }

    /// The DSP has taken or refused the resource in `tag`.
    // TRLC-LINKS: REQ-FW-283, REQ-FW-260
    pub fn arrived(&mut self, tag: u32, is_good: bool) {
        if tag & TAG_PIECE != 0 {
            // a piece that was refused makes the DSP refuse the end as well
            self.flow.owed = self.flow.owed.saturating_sub(1);
            return;
        }
        let id = tag & 0xFF;
        self.coming.retain(|c| *c != id);
        if !is_good {
            self.lost(id);
        }
    }

    /// The bank lacks the data of resource `id`: it is sent again when it is wanted.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-264
    fn lost(&mut self, id: u32) {
        let k = (id as usize).saturating_sub(1);
        let kept = self.banks.get_mut(k / BANK_SLOTS);
        if let Some(k) = kept.and_then(|b| b.0.get_mut(k % BANK_SLOTS)) {
            k.item = None;
        }
    }

    /// The graph that waits is not wanted any more, nor its data.
    // TRLC-LINKS: REQ-FW-284, REQ-FW-287
    pub fn abandon(&mut self) {
        for id in core::mem::take(&mut self.coming) {
            self.lost(id);
        }
        for s in core::mem::take(&mut self.queue) {
            self.give_up(s);
        }
        // a DSP that has not answered may never do so
        self.flow = Flow::default();
        self.bank = self.playing;
    }

    /// Whether everything is sent and the graph sent last plays.
    // TRLC-LINKS: REQ-FW-282
    pub fn is_quiet(&self) -> bool {
        let is_empty = self.queue.is_empty() && self.live.is_empty();
        is_empty && self.front.is_none() && !self.is_settling()
    }

    /// Whether a graph has been sent that does not play yet.
    // TRLC-LINKS: REQ-FW-336, REQ-FW-406
    pub fn is_settling(&self) -> bool {
        self.unsettled > 0
    }

    /// Whether the DSP is to give up the graph it plays.
    // TRLC-LINKS: REQ-FW-283
    fn changes_graph(&self) -> bool {
        matches!(self.queue.front(), Some(Step::Msg(m)) if m.op == op::GRAPH_BEGIN)
    }

    /// Whether the graph wanted last has been sent and plays.
    // TRLC-LINKS: REQ-FW-302
    pub fn plays_the_last(&self) -> bool {
        self.plays() && !self.has_graph()
    }

    /// Whether a graph waits to be sent, or the rest of one.
    // TRLC-LINKS: REQ-FW-286
    pub fn has_graph(&self) -> bool {
        let is_end = |m: &Msg| m.op == op::GRAPH_END;
        self.front.as_ref().is_some_and(is_end) || find(&self.queue, op::GRAPH_END).is_some()
    }

    /// The message to send next; it stays until [`Port::pop`]. With `hold` the graph that
    /// plays stays.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-010, REQ-FW-283, REQ-FW-401
    pub fn front(&mut self, files: &mut impl Files, hold: bool) -> Option<&mut Msg> {
        if self.front.is_none() {
            self.front = self.live.pop_front();
        }
        if self.front.is_none() && !(hold && self.changes_graph()) {
            let (settling, is_full) = (self.is_settling(), self.flow.is_full());
            let waits = |s: &Step| match s {
                Step::Msg(_) => false,
                Step::Free(_) => settling,
                Step::Res { .. } => is_full,
            };
            let q = if self.queue.is_empty() {
                &mut self.ahead
            } else {
                &mut self.queue
            };
            if !q.front().is_some_and(waits) {
                self.front = expand(q, files);
                self.note_transfer();
            }
        }
        self.front.as_mut()
    }

    /// Remember what the DSP will answer to the front message.
    // TRLC-LINKS: REQ-FW-283, REQ-FW-287
    fn note_transfer(&mut self) {
        match &mut self.front {
            Some(m) if m.op == op::RES_DATA => self.flow.count(m),
            Some(m) if m.op == op::RES_END => self.coming.push(m.operands[1]),
            // it goes, even when another graph is wanted before the link takes it
            Some(m) if m.op == op::GRAPH_END => self.playing = self.bank,
            _ => {}
        }
    }

    /// The front message has been sent: its operation.
    // TRLC-LINKS: REQ-FW-010
    pub fn pop(&mut self) -> Option<u8> {
        let op = self.front.take()?.op;
        if op == op::GRAPH_END {
            self.unsettled += 1;
            self.is_refused = false;
        }
        Some(op)
    }

    /// The DSP says that a graph plays: the first of those it has not said so of.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-337, REQ-FW-406
    pub fn settled(&mut self) {
        self.unsettled = self.unsettled.saturating_sub(1);
    }

    /// Whether the graph sent last plays, also when another one waits.
    // TRLC-LINKS: REQ-FW-398
    pub fn plays(&self) -> bool {
        !(self.is_settling() || self.is_refused)
    }

    /// The DSP refused the end of a graph, of which it says nothing more; when a newer one is on its way,
    /// that one counts.
    // TRLC-LINKS: REQ-FW-337, REQ-FW-406
    pub fn refused(&mut self) {
        self.unsettled = self.unsettled.saturating_sub(1);
        self.is_refused = self.unsettled == 0;
    }

    /// Whether the graph wanted last is on the DSP.
    // TRLC-LINKS: REQ-FW-269
    pub fn is_idle(&self) -> bool {
        self.queue.is_empty()
    }
}

/// The first message of a queue; a resource's step stays until it is done.
// TRLC-LINKS: REQ-FW-260
fn expand(q: &mut VecDeque<Step>, files: &mut impl Files) -> Option<Msg> {
    let (id, mut source, next) = match q.pop_front()? {
        Step::Msg(m) => return Some(m),
        Step::Free(id) => return Some(Msg::new(op::RES_FREE, &[id])),
        Step::Res { id, source, next } => (id, source, next),
    };
    let want = &source.want;
    let (m, sent) = match next {
        None => (Msg::new(op::RES_BEGIN, &[id, want.kind, want.words]), 0),
        Some(at) if at >= want.words => return Some(last_of(id)),
        Some(at) => {
            let mut o = alloc::vec![id, at];
            o.extend(source.read(at, files));
            (Msg::new(op::RES_DATA, &o), at + CHUNK)
        }
    };
    let next = Some(sent);
    q.push_front(Step::Res { id, source, next });
    Some(m)
}

/// The end of a resource: the DSP has checked it when it confirms this.
// TRLC-LINKS: REQ-FW-260, REQ-FW-283
fn last_of(id: u32) -> Msg {
    let mut m = Msg::new(op::RES_END, &[id]);
    m.operands[0] = TAG_ACK | TAG_RES | id;
    m
}

/// Forget what is in bank number `n`; the steps that free it.
// TRLC-LINKS: REQ-FW-260
fn empty(bank: &mut Bank, n: usize) -> impl Iterator<Item = Step> {
    let count = core::mem::take(&mut bank.0).len();
    (0..count).map(move |i| Step::Free(resource_id(n, i)))
}

/// The resource ids of `wants` in bank number `n`; `steps` get what is missing.
// TRLC-LINKS: REQ-FW-260
fn place(
    bank: &mut Bank,
    (n, wants): (usize, &[Want]),
    steps: &mut Vec<Step>,
) -> Vec<(ItemId, u32)> {
    let id_of = |w: &Want| {
        if let Some(i) = bank.slot(&w.item) {
            return (w.item, resource_id(n, i));
        }
        let id = resource_id(n, bank.0.len());
        bank.0.push(Kept {
            item: Some(w.item),
            words: room(w),
        });
        steps.push(Step::Res {
            id,
            source: Source::new(w.clone()),
            next: None,
        });
        (w.item, id)
    };
    wants.iter().map(id_of).collect()
}

// TRLC-LINKS: REQ-FW-260
fn resource_id(bank: usize, slot: usize) -> u32 {
    (1 + slot + BANK_SLOTS * bank) as u32
}

#[cfg(test)]
mod tests;
