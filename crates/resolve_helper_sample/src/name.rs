/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use resolve_helper::{ResolveTarget, ResolveWithContext};

pub struct Name<T> {
    pub raw: String,
    _t: std::marker::PhantomData<T>,
}

impl<T> Name<T> {
    pub fn new(raw: impl Into<String>) -> Self {
        Self {
            raw: raw.into(),
            _t: std::marker::PhantomData,
        }
    }
}

impl<T> Clone for Name<T> {
    fn clone(&self) -> Self {
        Self::new(self.raw.clone())
    }
}

impl<T> ResolveWithContext for Name<T>
where
    T: ResolveTarget<Name<T>>,
{
    type Target = T;
    type Context = T::Context;
}
