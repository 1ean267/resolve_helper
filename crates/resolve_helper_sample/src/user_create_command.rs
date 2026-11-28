/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use resolve_helper::ResolveWithContext;

#[derive(Debug, Clone, ResolveWithContext)]
pub struct UserUpdateCommand {
    pub name: String,
    pub email: String,
    pub age: u32,
}
