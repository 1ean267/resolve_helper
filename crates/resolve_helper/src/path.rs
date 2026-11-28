/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

/*
 * Based on path-to-error (https://github.com/dtolnay/path-to-error).
 *
 * Licensed under the MIT License (https://github.com/dtolnay/path-to-error/blob/master/LICENSE-MIT):
 *
 *   Permission is hereby granted, free of charge, to any
 *   person obtaining a copy of this software and associated
 *   documentation files (the "Software"), to deal in the
 *   Software without restriction, including without
 *   limitation the rights to use, copy, modify, merge,
 *   publish, distribute, sublicense, and/or sell copies of
 *   the Software, and to permit persons to whom the Software
 *   is furnished to do so, subject to the following
 *   conditions:
 *
 *   The above copyright notice and this permission notice
 *   shall be included in all copies or substantial portions
 *   of the Software.
 *
 *   THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
 *   ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
 *   TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
 *   PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
 *   SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
 *   CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
 *   OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
 *   IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
 *   DEALINGS IN THE SOFTWARE.
 */

use std::{
    fmt::{self, Display},
    slice,
    string::String,
    vec::Vec,
};

/// Structured path to the error value in the input.
///
/// Use `path.to_string()` to get a string representation of the path with
/// segments separated by periods, or use `path.iter()` to iterate over
/// individual segments of the path.
#[derive(Clone, Debug, Default)]
pub struct Path {
    segments: Vec<Segment>,
}

impl Path {
    /// Creates an empty path representing the root of the input.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            segments: Vec::new(),
        }
    }

    /// Creates a path from segments ordered from outermost to innermost.
    ///
    /// An empty iterator represents the root path.
    #[must_use]
    pub fn new(segments: impl IntoIterator<Item = Segment>) -> Self {
        Self {
            segments: segments.into_iter().collect(),
        }
    }

    /// Returns an iterator with element type [`&Segment`][Segment].
    #[must_use]
    pub fn iter(&self) -> Segments<'_> {
        Segments {
            iter: self.segments.iter(),
        }
    }

    /// Prepends a segment to this path.
    ///
    /// The new segment becomes the outermost segment, before all existing
    /// segments.
    pub fn prepend(&mut self, segment: Segment) {
        self.segments.insert(0, segment);
    }
}

impl Display for Path {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        if self.segments.is_empty() {
            return formatter.write_str(".");
        }

        let mut separator = "";
        for segment in self {
            if !matches!(segment, Segment::Seq { .. }) {
                formatter.write_str(separator)?;
            }
            write!(formatter, "{segment}")?;
            separator = ".";
        }

        Ok(())
    }
}

impl<'a> IntoIterator for &'a Path {
    type Item = &'a Segment;
    type IntoIter = Segments<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A typed segment in a [`Path`].
#[derive(Clone, Debug)]
pub enum Segment {
    /// An element at a zero-based sequence index.
    Seq {
        /// The zero-based position of the element.
        index: usize,
    },
    /// A field or map entry identified by its key.
    Map {
        /// The field name or map key.
        key: String,
    },
    /// An enum value identified by its variant name.
    Enum {
        /// The name of the enum variant.
        variant: String,
    },
    /// A location whose segment type or value is unknown.
    Unknown,
}

impl Display for Segment {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Seq { index } => write!(formatter, "[{index}]"),
            Self::Map { key } | Self::Enum { variant: key } => {
                write!(formatter, "{key}")
            }
            Self::Unknown => formatter.write_str("?"),
        }
    }
}

/// Iterator over segments of a path.
pub struct Segments<'a> {
    iter: slice::Iter<'a, Segment>,
}

impl<'a> Iterator for Segments<'a> {
    type Item = &'a Segment;

    fn next(&mut self) -> Option<Self::Item> {
        self.iter.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}

impl DoubleEndedIterator for Segments<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.iter.next_back()
    }
}

impl ExactSizeIterator for Segments<'_> {
    fn len(&self) -> usize {
        self.iter.len()
    }
}
