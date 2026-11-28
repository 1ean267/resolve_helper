/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, feature(rustdoc_internals))]
#![doc = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", "..", "/", "..", "/", "README.md"))]

pub use crate::path::{Path, Segment, Segments};

/// Derives [`ResolveWithContext`] implementations for structs and enums.
///
/// The derive creates a resolve target type whose fields are the
/// resolved targets of the source fields. See the crate-level documentation
/// for supported field attributes and examples.
#[cfg(feature = "macros")]
pub use resolve_helper_macros::ResolveWithContext;

mod impls;
mod path;

use nexustack::inject::ServiceProvider;
use thiserror::Error;

/// An error encountered while resolving a source value into its target.
///
/// Errors may originate from service lookup, field conflicts or validation,
/// missing referenced entities, or application-specific resolution logic.
#[derive(Debug, Error)]
pub enum ResolutionError {
    /// Resolution of a dependency from the service provider failed.
    #[error("service resolution failed: {0}")]
    ServiceResolutionFailed(#[from] nexustack::inject::InjectionError),

    /// A resolved value conflicts with another value at the given path.
    #[error("conflict at {path}: {message}")]
    Conflict {
        /// The structured location of the conflicting value.
        path: Path,
        /// A description of the conflict.
        message: String,
    },

    /// A value failed validation at the given path.
    #[error("validation failed at {path}: {message}")]
    Validation {
        /// The structured location of the invalid value.
        path: Path,
        /// A description of the validation failure.
        message: String,
    },

    /// A referenced entity could not be found at the given path.
    #[error("{entity_type} with reference {reference} was not found at {path}")]
    NotFound {
        /// The structured location of the missing reference.
        path: Path,
        /// The kind of entity that was expected.
        entity_type: String,
        /// The identifier or other reference used to find the entity.
        reference: String,
    },
    /// An application-specific resolution error.
    #[error("custom resolution error: {0}")]
    Custom(String),
}

impl ResolutionError {
    /// Prepends a segment to a structured error's path.
    ///
    /// For [`Self::Conflict`], [`Self::Validation`], and [`Self::NotFound`],
    /// the segment is prepended to the existing path. Service-resolution and
    /// custom errors are returned unchanged.
    ///
    /// # Parameters
    ///
    /// * `segment` - The typed path segment to prepend.
    ///
    /// # Examples
    ///
    /// ```
    /// use resolve_helper::{Path, ResolutionError, Segment};
    ///
    /// let error = ResolutionError::Validation {
    ///     path: Path::new([Segment::Map {
    ///         key: "name".to_owned(),
    ///     }]),
    ///     message: "is empty".to_owned(),
    /// }
    /// .with_path_segment(Segment::Map {
    ///     key: "user".to_owned(),
    /// });
    ///
    /// assert!(matches!(
    ///     error,
    ///     ResolutionError::Validation { path, .. }
    ///         if path.to_string() == "user.name"
    /// ));
    /// ```
    #[must_use]
    pub fn with_path_segment(mut self, segment: Segment) -> Self {
        match &mut self {
            Self::Conflict { path, .. }
            | Self::Validation { path, .. }
            | Self::NotFound { path, .. } => {
                path.prepend(segment);
            }
            Self::ServiceResolutionFailed(_) | Self::Custom(_) => {}
        }
        self
    }
}

/// Resolves a source value of type `S` into `Self`.
///
/// Implement this trait on the target type when resolution needs custom
/// behavior, a context value, or dependencies from a [`ServiceProvider`].
/// Implementations must return a `Send` future so resolution can be used in
/// multithreaded asynchronous contexts.
///
/// # Type Parameters
///
/// * `S` - The source type consumed by the resolver.
pub trait ResolveTarget<S>: Sized {
    /// The additional value required to resolve `S`.
    ///
    /// Use `()` when resolution requires no context.
    type Context;

    /// Converts `source` into this target type.
    ///
    /// # Parameters
    ///
    /// * `source` - The source value to consume and resolve.
    /// * `context` - The context value required by this resolver.
    /// * `service_provider` - The provider used to retrieve resolution
    ///   dependencies.
    ///
    /// # Returns
    ///
    /// A `Send` future that completes with the resolved target or a
    /// [`ResolutionError`].
    ///
    /// # Errors
    ///
    /// Returns an error when conversion, dependency resolution, validation, or
    /// another part of the resolution process fails.
    fn resolve(
        source: S,
        context: Self::Context,
        service_provider: &ServiceProvider,
    ) -> impl std::future::Future<Output = Result<Self, ResolutionError>> + Send;
}

/// Describes how a source value resolves, including its target and context.
///
/// Implement this trait for a source type to make its resolution available
/// through the default [`Self::resolve`] method. Deriving
/// [`ResolveWithContext`](macro@ResolveWithContext) generates the
/// implementation and a corresponding `<Source>Resolved` type.
pub trait ResolveWithContext: Sized {
    /// The type produced when this source value is resolved.
    type Target: ResolveTarget<Self, Context = Self::Context>;
    /// The context required to resolve this source value.
    ///
    /// A derived type combines the contexts of fields marked with
    /// `#[resolve(context)]`; use `()` when no caller-supplied context is
    /// needed.
    type Context;

    /// Resolves this value using the associated target and context.
    ///
    /// This default method delegates to [`ResolveTarget::resolve`] on
    /// [`Self::Target`].
    ///
    /// # Parameters
    ///
    /// * `self` - The source value to consume and resolve.
    /// * `context` - The context required by this source type.
    /// * `service_provider` - The provider used to retrieve resolution
    ///   dependencies.
    ///
    /// # Returns
    ///
    /// A `Send` future that completes with the associated target or a
    /// [`ResolutionError`].
    ///
    /// # Errors
    ///
    /// Returns an error if resolving this value or any of its components
    /// fails.
    fn resolve(
        self,
        context: Self::Context,
        service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self::Target, ResolutionError>> + Send {
        Self::Target::resolve(self, context, service_provider)
    }
}

/// Resolves source values that require no caller-supplied context.
///
/// This trait is blanket-implemented for every [`ResolveWithContext`] source
/// whose context is `()`. Use [`Self::resolve`] to resolve such a value without
/// passing an explicit unit context.
pub trait Resolve: Sized {
    /// The type produced when this source value is resolved.
    type Target: ResolveTarget<Self, Context = ()>;

    /// Resolves this value using the supplied service provider.
    ///
    /// # Parameters
    ///
    /// * `self` - The source value to consume and resolve.
    /// * `service_provider` - The provider used to retrieve resolution
    ///   dependencies.
    ///
    /// # Returns
    ///
    /// A `Send` future that completes with the associated target or a
    /// [`ResolutionError`].
    ///
    /// # Errors
    ///
    /// Returns an error if resolving this value or any of its components
    /// fails.
    fn resolve(
        self,
        service_provider: &ServiceProvider,
    ) -> impl std::future::Future<Output = Result<Self::Target, ResolutionError>> + Send {
        Self::Target::resolve(self, (), service_provider)
    }
}

impl<R> Resolve for R
where
    R: ResolveWithContext<Context = ()>,
{
    type Target = R::Target;
}

/// The resolved target type associated with a source type `T`.
///
/// This is shorthand for
/// `<T as ResolveWithContext>::Target`.
pub type Resolved<T> = <T as ResolveWithContext>::Target;

#[cfg(test)]
mod tests {
    use super::{Path, ResolutionError, Segment};

    #[test]
    fn prefixes_nested_resolution_error_paths() {
        let error = ResolutionError::Validation {
            path: Path::new([Segment::Map {
                key: "inner".to_owned(),
            }]),
            message: "invalid value".to_owned(),
        }
        .with_path_segment(Segment::Map {
            key: "user".to_owned(),
        });

        let ResolutionError::Validation { path, .. } = error else {
            panic!("expected a validation error");
        };
        assert_eq!(path.to_string(), "user.inner");
        let mut segments = path.iter();
        assert!(matches!(
            segments.next(),
            Some(Segment::Map { key }) if key == "user"
        ));
        assert!(matches!(
            segments.next(),
            Some(Segment::Map { key }) if key == "inner"
        ));
        assert!(segments.next().is_none());
    }
}
