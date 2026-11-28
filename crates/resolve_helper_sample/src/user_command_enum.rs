/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use nexustack::inject::ServiceProvider;
use resolve_helper::{ResolutionError, ResolveTarget, ResolveWithContext};

#[derive(Debug, Clone, ResolveWithContext)]
pub enum UserCommand {
    Create {
        #[resolve(target = "ResolvedName")]
        name: String,
        email: String,
        #[resolve(context)]
        age: u32,
    },
    Rename {
        #[resolve(target = "EmailResolvedName", context_from = "email")]
        name: String,
        email: String,
    },
    Update(#[resolve(context = "false")] String, u32),
    Delete,
}

#[derive(Debug, Clone)]
pub struct ResolvedName(pub String);

impl ResolveTarget<String> for ResolvedName {
    type Context = ();

    async fn resolve(
        source: String,
        _context: Self::Context,
        _service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self(source))
    }
}

pub struct EmailContext(pub String);

impl<'a> From<&'a String> for EmailContext {
    fn from(email: &'a String) -> Self {
        Self(email.clone())
    }
}

#[derive(Debug, Clone)]
pub struct EmailResolvedName {
    pub name: String,
    pub email: String,
}

impl ResolveTarget<String> for EmailResolvedName {
    type Context = EmailContext;

    async fn resolve(
        source: String,
        context: Self::Context,
        _service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self {
            name: source,
            email: context.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn enum_example_resolves_each_variant() {
        let service_provider = nexustack::inject::ServiceCollection::new().build();
        let context = ((),);

        let create = UserCommand::Create {
            name: "Ada".to_owned(),
            email: "ada@example.com".to_owned(),
            age: 37,
        }
        .resolve(context.clone(), &service_provider)
        .await;
        assert!(create.is_ok());

        let rename = UserCommand::Rename {
            name: "Ada".to_owned(),
            email: "ada@example.com".to_owned(),
        }
        .resolve(context.clone(), &service_provider)
        .await;
        assert!(rename.is_ok());

        let update = UserCommand::Update("Ada".to_owned(), 37)
            .resolve(context.clone(), &service_provider)
            .await;
        assert!(update.is_ok());

        let delete = UserCommand::Delete
            .resolve(context, &service_provider)
            .await;
        assert!(delete.is_ok());
    }
}
