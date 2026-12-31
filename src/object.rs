//! Native runtime object model (RFC-0003 / issue #264, stage 1).
//!
//! This module defines the heap object header and reference counting used by
//! the native codegen runtime. It is intentionally small and self-contained so
//! it can land before the codegen switches to it.

use std::cell::Cell;

/// Kind tag for heap objects. The set grows as stages land; only kinds that
/// can participate in reference cycles are tracked by the cycle collector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ObjKind {
    Str = 1,
    List = 2,
    Dict = 3,
    Instance = 4,
    Exception = 5,
    Traceback = 6,
}

impl ObjKind {
    pub fn can_form_cycle(self) -> bool {
        matches!(
            self,
            ObjKind::List | ObjKind::Dict | ObjKind::Instance | ObjKind::Exception
        )
    }
}

/// Common header for every heap object.
#[derive(Debug)]
pub struct ObjHeader {
    pub refcount: Cell<usize>,
    pub kind: ObjKind,
}

impl ObjHeader {
    pub fn new(kind: ObjKind) -> Self {
        Self {
            refcount: Cell::new(1),
            kind,
        }
    }

    pub fn incref(&self) {
        let rc = self.refcount.get();
        // Saturate instead of wrapping; a saturated refcount is never freed.
        self.refcount
            .set(if rc == usize::MAX { rc } else { rc + 1 });
    }

    /// Decrements the refcount and returns true when it reached zero.
    pub fn decref(&self) -> bool {
        let rc = self.refcount.get();
        if rc == 0 {
            debug_assert!(false, "decref below zero");
            return false;
        }
        if rc == usize::MAX {
            return false;
        }
        let next = rc - 1;
        self.refcount.set(next);
        next == 0
    }
}

/// A heap-allocated UTF-8 string object.
#[derive(Debug)]
pub struct StrObj {
    pub header: ObjHeader,
    pub value: String,
}

impl StrObj {
    pub fn new(value: String) -> Box<Self> {
        Box::new(Self {
            header: ObjHeader::new(ObjKind::Str),
            value,
        })
    }
}

/// A heap-allocated exception object.
#[derive(Debug)]
pub struct ExceptionObj {
    pub header: ObjHeader,
    pub type_name: String,
    pub message: String,
    pub traceback: Option<Box<TracebackObj>>,
}

impl ExceptionObj {
    pub fn new(type_name: String, message: String) -> Box<Self> {
        Box::new(Self {
            header: ObjHeader::new(ObjKind::Exception),
            type_name,
            message,
            traceback: None,
        })
    }

    pub fn with_traceback(mut self: Box<Self>, traceback: Box<TracebackObj>) -> Box<Self> {
        self.traceback = Some(traceback);
        self
    }

    /// Render like CPython's traceback text for parity comparisons.
    pub fn render(&self) -> String {
        let mut out = String::new();
        if let Some(tb) = &self.traceback {
            out.push_str("Traceback (most recent call last):\n");
            tb.render_into(&mut out);
        }
        if self.message.is_empty() {
            out.push_str(&self.type_name);
            out.push('\n');
        } else {
            out.push_str(&self.type_name);
            out.push_str(": ");
            out.push_str(&self.message);
            out.push('\n');
        }
        out
    }
}

/// One traceback frame, linked from most recent to oldest caller.
#[derive(Debug)]
pub struct TracebackObj {
    pub header: ObjHeader,
    pub file: String,
    pub line: usize,
    pub function: String,
    pub next: Option<Box<TracebackObj>>,
}

impl TracebackObj {
    pub fn new(
        file: String,
        line: usize,
        function: String,
        next: Option<Box<TracebackObj>>,
    ) -> Box<Self> {
        Box::new(Self {
            header: ObjHeader::new(ObjKind::Traceback),
            file,
            line,
            function,
            next,
        })
    }

    fn render_into(&self, out: &mut String) {
        // Render oldest-first to match Python.
        if let Some(next) = &self.next {
            next.render_into(out);
        }
        out.push_str(&format!(
            "  File \"{}\", line {}, in {}\n",
            self.file, self.line, self.function
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn str_obj_starts_with_refcount_one() {
        let s = StrObj::new("hello".to_string());
        assert_eq!(s.header.refcount.get(), 1);
        assert_eq!(s.header.kind, ObjKind::Str);
        assert_eq!(s.value, "hello");
    }

    #[test]
    fn incref_and_decref_update_refcount() {
        let s = StrObj::new("x".to_string());
        s.header.incref();
        assert_eq!(s.header.refcount.get(), 2);
        assert!(!s.header.decref());
        assert_eq!(s.header.refcount.get(), 1);
        assert!(s.header.decref());
        assert_eq!(s.header.refcount.get(), 0);
    }

    #[test]
    fn exception_render_without_traceback_matches_python_shape() {
        let e = ExceptionObj::new("ValueError".to_string(), "bad".to_string());
        assert_eq!(e.render(), "ValueError: bad\n");
    }

    #[test]
    fn exception_render_without_message_matches_python_shape() {
        let e = ExceptionObj::new("ValueError".to_string(), String::new());
        assert_eq!(e.render(), "ValueError\n");
    }

    #[test]
    fn traceback_renders_oldest_first() {
        let inner = TracebackObj::new("a.py".to_string(), 1, "inner".to_string(), None);
        let outer = TracebackObj::new("a.py".to_string(), 3, "outer".to_string(), Some(inner));
        let e =
            ExceptionObj::new("RuntimeError".to_string(), "boom".to_string()).with_traceback(outer);
        let rendered = e.render();
        let expected = concat!(
            "Traceback (most recent call last):\n",
            "  File \"a.py\", line 1, in inner\n",
            "  File \"a.py\", line 3, in outer\n",
            "RuntimeError: boom\n",
        );
        assert_eq!(rendered, expected);
    }

    #[test]
    fn cycle_candidate_kinds_are_marked() {
        assert!(ObjKind::List.can_form_cycle());
        assert!(ObjKind::Dict.can_form_cycle());
        assert!(ObjKind::Instance.can_form_cycle());
        assert!(!ObjKind::Str.can_form_cycle());
        assert!(!ObjKind::Traceback.can_form_cycle());
    }
}
