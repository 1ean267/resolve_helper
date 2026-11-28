/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use std::cell::RefCell;
use std::collections::HashMap;

use crate::name::Name;
use crate::user::User;
use nexustack::inject::ServiceProvider;
use resolve_helper::{Path, ResolutionError, ResolveTarget};

#[derive(Default)]
pub struct UserRepository {
    users: RefCell<HashMap<String, User>>,
}

impl UserRepository {
    pub fn new() -> Self {
        Self {
            users: RefCell::new(HashMap::new()),
        }
    }

    pub fn get_user_by_name(&self, name: &Name<User>) -> Option<User> {
        self.users.borrow().get(&name.raw).cloned()
    }

    pub fn create_user(&self, user: User) {
        self.users.borrow_mut().insert(user.name.raw.clone(), user);
    }

    pub fn delete_user(&self, user: User) {
        self.users.borrow_mut().remove(&user.name.raw);
    }

    pub fn update_user(&self, user: User) {
        self.users.borrow_mut().insert(user.name.raw.clone(), user);
    }
}

impl ResolveTarget<Name<User>> for User {
    type Context = ();

    async fn resolve(
        source: Name<User>,
        _context: (),
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let repository = service_provider.resolve::<UserRepository>()?;
        repository
            .get_user_by_name(&source)
            .ok_or_else(|| ResolutionError::NotFound {
                path: Path::empty(),
                entity_type: stringify!(User).to_owned(),
                reference: source.raw.clone(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Name, User, UserRepository};

    fn user(name: &str, email: &str) -> User {
        User {
            name: Name::new(name),
            email: email.to_owned(),
            age: 30,
        }
    }

    #[test]
    fn stores_updates_and_deletes_users_by_name() {
        let repository = UserRepository::new();
        let initial_user = user("Ada", "ada@example.com");
        let lookup = initial_user.name.clone();

        repository.create_user(initial_user);
        assert_eq!(
            repository.get_user_by_name(&lookup).unwrap().email,
            "ada@example.com"
        );

        repository.update_user(user("Ada", "ada@new.example"));
        assert_eq!(
            repository.get_user_by_name(&lookup).unwrap().email,
            "ada@new.example"
        );

        repository.delete_user(user("Ada", ""));
        assert!(repository.get_user_by_name(&lookup).is_none());
    }
}
