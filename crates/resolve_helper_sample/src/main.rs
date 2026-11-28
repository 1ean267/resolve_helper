/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use nexustack::inject::ServiceCollection;
use resolve_helper::Resolve as _;
use resolve_helper_sample::user_create::UserCreateCommand;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let service_provider = ServiceCollection::new().build();
    let command = UserCreateCommand {
        age: 30,
        name: "John Doe".to_owned(),
        email: "john.doe@example.com".to_owned(),
    };

    let resolved = command
        .resolve(&service_provider)
        .await
        .expect("sample command should resolve");
    println!("Resolved name: {:?}", resolved.name);
}
