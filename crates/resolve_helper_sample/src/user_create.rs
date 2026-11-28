/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use nexustack::inject::ServiceProvider;
use resolve_helper::{ResolutionError, ResolveTarget, ResolveWithContext};

#[derive(Debug, Clone, ResolveWithContext)]
pub struct UserCreateCommand {
    #[resolve(target = "ResolvedName")]
    pub name: String,
    pub email: String,
    pub age: u32,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derive_supports_custom_target_types() {
        fn assert_name_type(target: <UserCreateCommand as ResolveWithContext>::Target) {
            let _: ResolvedName = target.name;
        }

        let _ = assert_name_type;
    }
}
