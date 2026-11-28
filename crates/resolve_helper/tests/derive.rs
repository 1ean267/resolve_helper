/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

#![allow(missing_docs, clippy::cargo_common_metadata)]

use nexustack::inject::ServiceProvider;
use resolve_helper::{Path, ResolutionError, ResolveTarget, ResolveWithContext};

struct ContextualField;
struct ResolvedContextualField(String);
struct Email(String);
struct ResolvedEmail;

impl From<&Email> for String {
    fn from(email: &Email) -> Self {
        email.0.clone()
    }
}

impl ResolveTarget<Email> for ResolvedEmail {
    type Context = ();

    fn resolve(
        _source: Email,
        _context: Self::Context,
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Ok(Self))
    }
}

impl ResolveWithContext for Email {
    type Target = ResolvedEmail;
    type Context = ();
}

impl ResolveTarget<ContextualField> for ResolvedContextualField {
    type Context = String;

    fn resolve(
        _source: ContextualField,
        context: Self::Context,
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Ok(Self(context)))
    }
}

impl ResolveWithContext for ContextualField {
    type Target = ResolvedContextualField;
    type Context = String;
}

#[derive(ResolveWithContext)]
struct ContextBearingCommand {
    #[resolve(context)]
    value: ContextualField,
}

#[derive(ResolveWithContext)]
struct ContextFromCommand {
    #[resolve(context_from = "email")]
    value: ContextualField,
    email: Email,
}

struct NotResolvable;

#[derive(ResolveWithContext)]
struct SkippedAndRenamedCommand {
    #[resolve(skip)]
    ignored: NotResolvable,
    #[resolve(skip)]
    email: Email,
    #[resolve(skip = "false")]
    retained: String,
    #[resolve(context_from = "email", rename = "resolved_value")]
    value: ContextualField,
}

#[derive(ResolveWithContext)]
struct TupleCommand(String, u32);

#[derive(ResolveWithContext)]
struct GenericCommand<T>
where
    T: ResolveWithContext<Context = ()> + Send,
{
    value: T,
}

struct FailingValue;
struct ResolvedFailingValue;

impl ResolveTarget<FailingValue> for ResolvedFailingValue {
    type Context = ();

    fn resolve(
        _source: FailingValue,
        _context: (),
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Err(ResolutionError::Validation {
            path: Path::new([]),
            message: "invalid".to_owned(),
        }))
    }
}

impl ResolveWithContext for FailingValue {
    type Target = ResolvedFailingValue;
    type Context = ();
}

#[derive(ResolveWithContext)]
enum FailureEnum {
    Create { value: FailingValue },
}

#[test]
fn derive_combines_contexts_and_preserves_field_targets() {
    fn assert_context<T: ResolveWithContext<Context = (String,)>>() {}
    fn assert_target_field(target: &<ContextBearingCommand as ResolveWithContext>::Target) {
        let _: ResolvedContextualField = target.value;
    }

    assert_context::<ContextBearingCommand>();
    let _ = assert_target_field;
}

#[test]
fn derive_supports_source_context_tuple_and_generic_structs() {
    fn assert_context<T: ResolveWithContext<Context = ()>>() {}

    assert_context::<ContextFromCommand>();
    assert_context::<TupleCommand>();
    assert_context::<GenericCommand<String>>();
}

#[tokio::test]
async fn derived_resolution_consumes_fields_after_context_conversion() {
    let service_provider = nexustack::inject::ServiceCollection::new().build();
    let command = ContextFromCommand {
        value: ContextualField,
        email: Email("context value".to_owned()),
    };
    let resolved = command.resolve((), &service_provider).await.unwrap();
    assert_eq!(resolved.value.0, "context value");
}

#[tokio::test]
async fn derive_skips_fields_and_uses_skipped_fields_as_context_sources() {
    fn assert_renamed_field(target: &<SkippedAndRenamedCommand as ResolveWithContext>::Target) {
        let _: ResolvedContextualField = target.resolved_value;
    }

    let service_provider = nexustack::inject::ServiceCollection::new().build();
    let command = SkippedAndRenamedCommand {
        ignored: NotResolvable,
        email: Email("renamed context".to_owned()),
        retained: "not skipped".to_owned(),
        value: ContextualField,
    };

    let resolved = command.resolve((), &service_provider).await.unwrap();
    assert_eq!(resolved.resolved_value.0, "renamed context");
    assert_eq!(resolved.retained, "not skipped");
    let _ = assert_renamed_field;
}

#[tokio::test]
async fn enum_resolution_paths_include_variant_and_field_segments() {
    let service_provider = nexustack::inject::ServiceCollection::new().build();
    let error = FailureEnum::Create {
        value: FailingValue,
    }
    .resolve((), &service_provider)
    .await
    .err()
    .expect("the failing value should return an error");

    assert!(matches!(
        error,
        ResolutionError::Validation { path, .. }
            if path.to_string() == "Create.value"
    ));
}
