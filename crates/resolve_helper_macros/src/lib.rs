/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

//! Helper crate that provides the derive macro for `resolve_helper`.
//!
//! For usage and API documentation, see the [`resolve_helper` crate documentation](https://docs.rs/resolve_helper).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, feature(rustdoc_internals))]

extern crate proc_macro;

mod ast;
mod resolve_with_context;

use proc_macro::TokenStream;

/// Derives [`ResolveWithContext`] implementations for structs and enums.
///
/// The derive creates a resolve target type whose fields are the
/// resolved targets of the source fields. See the crate-level documentation
/// for supported field attributes and examples.
#[proc_macro_derive(ResolveWithContext, attributes(resolve))]
pub fn derive_resolve_with_context(input: TokenStream) -> TokenStream {
    resolve_with_context::expand(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
