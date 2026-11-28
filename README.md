# `resolve_helper`

`resolve_helper` provides a small, asynchronous framework for converting
application input or other source values into resolved target values. A
resolution can transform data, validate it, look up related entities, and use
dependencies from a `nexustack` service provider. Resolvers return structured
errors and derived resolvers attach field or tuple-index paths to errors as
they bubble up.

The crate is useful when a request or command is not yet in the shape needed by
the application. Instead of mixing input parsing, validation, dependency
lookup, and domain construction into a handler, define how each source type
resolves and compose those definitions across structs and enums.

Resolution consumes its source value. This permits moving values that are not
`Clone`, including collections and synchronization primitives, without
requiring a deep copy.

## Add the crate

Add `resolve_helper` to your dependencies. The `macros` feature controls
whether the `ResolveWithContext` derive macro is re-exported, and is enabled
by default. The derive expands to code that names `nexustack` directly, so
applications deriving `ResolveWithContext` should also declare `nexustack` as
a dependency:

```toml
[dependencies]
resolve_helper = "0.1"
nexustack = "0.2"
```

If you disable default features, enable `macros` explicitly to use the derive:

```toml
[dependencies]
resolve_helper = { version = "0.1", default-features = false, features = ["macros"] }
```

With default features disabled and `macros` omitted, the derive macro is not
available; implement `ResolveTarget` and `ResolveWithContext` manually instead.

Optional identity implementations for external types can be enabled with the
`chrono`, `cron`, `url`, and `uuid` features.

## Basic concepts

- **Source**: the input type being converted.
- **Target**: the output type, declared by
  [`ResolveWithContext::Target`](crate::ResolveWithContext::Target) and
  constructed by [`ResolveTarget::resolve`](crate::ResolveTarget::resolve).
- **Context**: additional caller-supplied information needed during
  resolution. Use `()` when no extra information is needed.
- **Service provider**: a `nexustack::inject::ServiceProvider` passed to each
  resolver for resolving runtime dependencies.

Implement [`ResolveTarget<S>`](crate::ResolveTarget) on a target type to define
how it is built from a source. Implement [`ResolveWithContext`](crate::ResolveWithContext)
for the source to associate that target and its context. The
[`Resolve`](crate::Resolve) convenience trait is automatically available when
the associated context is `()`.

All resolver futures must be `Send`. A resolver may return
[`ResolutionError`](crate::ResolutionError), which includes service-resolution,
conflict, validation, not-found, and custom error variants.

## Example 1: derive a resolver with field context

The derive macro creates a target type associated with `CreateAccount`, with
the same field layout as the source and each field replaced by its resolved
target type. The `context_from` attribute below converts a reference to the
source `email` field into the `String` context expected by `Greeting`.

```rust
use nexustack::inject::{ServiceCollection, ServiceProvider};
use resolve_helper::{ResolutionError, ResolveTarget, ResolveWithContext};

struct Greeting(String);
struct ResolvedGreeting(String);

impl ResolveTarget<Greeting> for ResolvedGreeting {
    type Context = String;

    async fn resolve(
        source: Greeting,
        email: String,
        _service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self(format!("{} <{}>", source.0, email)))
    }
}

#[derive(ResolveWithContext)]
struct CreateAccount {
    #[resolve(target = "ResolvedGreeting", context_from = "email")]
    greeting: Greeting,
    email: String,
}

async fn create_account() -> Result<(), ResolutionError> {
    let service_provider = ServiceCollection::new().build();
    let command = CreateAccount {
        greeting: Greeting("Welcome".to_owned()),
        email: "person@example.com".to_owned(),
    };

    let resolved = command.resolve((), &service_provider).await?;
    assert_eq!(resolved.greeting.0, "Welcome <person@example.com>");
    Ok(())
}
```

The derive supports named, tuple, and unit structs, as well as enums with
named, tuple, or unit variants. Union types are not supported. For a field
without an explicit `target`, the field type must implement
`ResolveWithContext`; the derived target field uses that implementation's
associated target. Use `#[resolve(target = "TargetType")]` to select a target
type explicitly when the desired `ResolveTarget` implementation is not the
field type's associated target.

### Field attributes

Attributes are applied to fields with `#[resolve(...)]`:

- `#[resolve(context)]` or `#[resolve(context = "true")]` inherits that field resolver's context from the
  derived value's context tuple. Contexts are ordered by field declaration
  order (and, for enums, variant declaration order).
- `#[resolve(context = "false")]` explicitly supplies `()` to that field.
  Without `context` or `context_from`, `()` is also supplied.
- `#[resolve(context_from = "field_name")]` derives the field resolver's
  context from a reference to another named field in the same struct or enum
  variant. That reference must implement `Into<FieldContext>`.
- `#[resolve(target = "TargetType")]` sets the target type for this field.
  The specified type must implement `ResolveTarget<SourceFieldType>`.
- `#[resolve(skip)]` or `#[resolve(skip = "true")]` leaves the source field
  out of the generated target and does not resolve it. The source field remains
  available to other fields' `context_from` attributes.
- `#[resolve(skip = "false")]` behaves as if `skip` were absent, so the field
  is resolved and included in the generated target. It can be combined with
  the other field options.
- `#[resolve(rename = "target_field")]` changes the field name in the generated
  target while leaving the source field name unchanged. It applies to named
  struct and enum-variant fields; tuple fields cannot be renamed.

`context` and `context_from` cannot be combined on the same field. The
`context_from` field must exist in the same struct or variant. An enabled
`skip` is mutually exclusive with `context`, `context_from`, `target`, and
`rename`.
Tuple fields can use inherited or unit context, but do not have names for
`context_from` or `rename`.

## Example 2: resolve and validate a create-order command

This example resolves an order name and a list of products in the order. An
explicit, non-empty order name is preserved as `Provided`; if it is absent, a
generated name is returned as `Generated`. For demonstration purposes, each product ID is looked up in an
in-memory repository registered with the service provider. The built-in
`Vec` resolver resolves each product and adds its index to any error path.
`OrderName` and `ProductId` are string newtypes in the command. `ProductId`
associates with `Product` through `ResolveWithContext`, so `OrderItem` only
needs to rename the resolved field; it does not need a `target` override.

```rust
use std::{
    collections::{hash_map::RandomState, HashMap},
    hash::BuildHasher,
};
use nexustack::inject::{ServiceCollection, ServiceProvider};
use resolve_helper::{Path, ResolutionError, ResolveTarget, ResolveWithContext};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ProductId(String);
struct OrderName(String);

enum ResolvedOrderName {
    Provided(String),
    Generated(String),
}

impl ResolveTarget<Option<OrderName>> for ResolvedOrderName {
    type Context = ();

    async fn resolve(
        source: Option<OrderName>,
        _context: (),
        _service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        match source {
            Some(name) if name.0.trim().is_empty() => {
                Err(ResolutionError::Validation {
                    path: Path::empty(),
                    message: "order name must not be empty".to_owned(),
                })
            }
            Some(name) => Ok(Self::Provided(name.0)),
            None => {
                let suffix = RandomState::new().hash_one("create-order");
                Ok(Self::Generated(format!("order-{suffix:016x}")))
            }
        }
    }
}

#[derive(Clone)]
struct Product {
    id: ProductId,
    name: String,
}

#[derive(Clone)]
struct ProductRepository {
    products: HashMap<ProductId, Product>,
}

impl ProductRepository {
    fn with_examples() -> Self {
        let products = [
            (
                ProductId("product-1".to_owned()),
                Product {
                    id: ProductId("product-1".to_owned()),
                    name: "Notebook".to_owned(),
                },
            ),
            (
                ProductId("product-2".to_owned()),
                Product {
                    id: ProductId("product-2".to_owned()),
                    name: "Pen".to_owned(),
                },
            ),
        ]
        .into();
        Self { products }
    }

    fn find(&self, id: &ProductId) -> Option<Product> {
        self.products.get(id).cloned()
    }
}

impl ResolveTarget<ProductId> for Product {
    type Context = ();

    async fn resolve(
        id: ProductId,
        _context: (),
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let repository = service_provider.resolve::<ProductRepository>()?;
        repository.find(&id).ok_or_else(|| ResolutionError::NotFound {
            path: Path::empty(),
            entity_type: "Product".to_owned(),
            reference: id.0,
        })
    }
}

impl ResolveWithContext for ProductId {
    type Target = Product;
    type Context = ();
}

#[derive(ResolveWithContext)]
struct OrderItem {
    #[resolve(rename = "product")]
    product_id: ProductId,
    quantity: u32,
}

#[derive(ResolveWithContext)]
struct CreateOrderCommand {
    #[resolve(target = "ResolvedOrderName")]
    name: Option<OrderName>,
    items: Vec<OrderItem>,
}

async fn create_order() -> Result<(), ResolutionError> {
    let mut services = ServiceCollection::new();
    services.add_value(ProductRepository::with_examples());
    let service_provider = services.build();

    let command = CreateOrderCommand {
        name: None,
        items: vec![OrderItem {
            product_id: ProductId("product-1".to_owned()),
            quantity: 2,
        }],
    };
    let order = command.resolve((), &service_provider).await?;

    let ResolvedOrderName::Generated(name) = order.name else {
        panic!("an absent name should be generated");
    };
    assert!(name.starts_with("order-"));
    let resolved_item = &order.items[0];
    assert_eq!(resolved_item.product.id.0, "product-1");
    assert_eq!(resolved_item.product.name, "Notebook");
    assert_eq!(resolved_item.quantity, 2);

    let invalid_command = CreateOrderCommand {
        name: Some(OrderName("   ".to_owned())),
        items: vec![],
    };
    let error = invalid_command
        .resolve((), &service_provider)
        .await
        .err()
        .expect("blank order names should be rejected");
    assert!(matches!(
        error,
        ResolutionError::Validation { path, .. } if path.to_string() == "name"
    ));
    Ok(())
}
```

The standard library's randomized hash state is used here to make a short
example suffix without adding a random-number dependency. It is not a
cryptographic identifier or a guarantee of uniqueness; production systems
should use an identifier generator appropriate to their needs.

The product resolver returns `NotFound` when an ID is absent, and the derived
resolvers add the product field and order-items index to that error's path
(for example, `items[0].product_id`). The name resolver returns a validation
error for a blank provided name, which the derived command reports at
`name`. This keeps command-level validation and entity lookups composable
while the repository itself is retrieved from the service provider.

## Resolution errors and paths

Return [`ResolutionError::Validation`](crate::ResolutionError::Validation),
[`ResolutionError::Conflict`](crate::ResolutionError::Conflict), or
[`ResolutionError::NotFound`](crate::ResolutionError::NotFound) with a path
that identifies the failing value. A [`Path`](crate::Path) stores typed
[`Segment`](crate::Segment)s: sequence indices, map or field keys, enum
variants, or unknown locations. Create paths with `Path::new`, supplying
segments from the outermost location to the innermost; an empty path represents
the root. The derive macro prepends the corresponding field key or tuple index
as the error moves outward. [`ResolutionError::with_path_segment`](crate::ResolutionError::with_path_segment)
can prepend a typed segment in a hand-written resolver as well. Use
`path.iter()` to inspect segments or `path.to_string()` for a display form such
as `items[0].product_id`. Service-provider errors and custom errors are not
path-modified.

## Built-in identity and recursive implementations

Leaf values that already have the desired shape resolve unchanged with unit
context. Standard leaf types include:

`()`; `bool`; `i8`, `i16`, `i32`, `i64`, `i128`, `isize`; `u8`, `u16`, `u32`,
`u64`, `u128`, `usize`; `f32`, `f64`; `char`; `String`; `CString`; `OsString`;
`PathBuf`; `NonZeroI8`, `NonZeroI16`, `NonZeroI32`, `NonZeroI64`, `NonZeroI128`,
`NonZeroIsize`; `NonZeroU8`, `NonZeroU16`, `NonZeroU32`, `NonZeroU64`,
`NonZeroU128`, `NonZeroUsize`; `Duration`; `SystemTime`; `IpAddr`, `Ipv4Addr`,
`Ipv6Addr`, `SocketAddr`, `SocketAddrV4`, and `SocketAddrV6`.

### Recursive generic containers

These implementations resolve their contained values and change the
container's element type to the corresponding target type:

- `Option<T>` becomes `Option<T::Target>`. Its context is `T::Context` and
  does not need to be `Clone`.
- `Result<T, E>` becomes `Result<T::Target, E::Target>`. Both branches must
  use the same context type; only the active branch is resolved, so the
  context does not need to be `Clone`.
- `Vec<T>`, `VecDeque<T>`, `LinkedList<T>`, and `BinaryHeap<T>` resolve each
  element. `BinaryHeap` additionally requires resolved elements to implement
  `Ord`.
- `BTreeSet<T>` and `HashSet<T>` resolve each element; resolved elements must
  implement `Ord`, or `Eq + Hash`, respectively. If two source values resolve
  to the same set element, resolution returns a conflict rather than silently
  dropping one.
- `BTreeMap<K, V>` and `HashMap<K, V>` resolve both keys and values. Key and
  value resolvers must use the same context type. Resolved keys must implement
  `Ord`, or `Eq + Hash`, respectively. If distinct source keys resolve to the
  same target key, resolution returns a conflict.
- Tuples from `(T0,)` through `(T0, ..., T15)` and arrays `[T; N]` resolve
  each member. All members of a multi-item tuple or array use the same
  cloneable context type.
- `RangeFrom<T>`, `RangeTo<T>`, `Bound<T>`, `Wrapping<T>`, and `Saturating<T>`
  resolve their single contained value with its context, without requiring
  `Clone`. `RangeInclusive<T>` resolves both endpoints with a cloned shared
  context.
- `Box<T>` resolves its owned, sized value without requiring a cloneable
  context. `Box<[T]>` resolves each slice element with a cloned shared
  context. Identity implementations are also provided for `Box<str>`,
  `Box<CStr>`, `Box<OsStr>`, `Box<Path>`, `Box<dyn Any + Send>`,
  `Box<dyn Any + Send + Sync>`, `Box<dyn Error + Send>`, and
  `Box<dyn Error + Send + Sync>`.
- `Mutex<T>`, `RwLock<T>`, `Cell<T>`, and `RefCell<T>` resolve their single
  contained value without requiring a cloneable context. Resolution of a
  poisoned mutex or read-write lock returns a custom error.

Multi-item containers clone the provided context once for each contained
value. Collection failures include location segments in their error paths:
sequence and tuple indices use `[index]`, map keys and values use
`[index].key` and `[index].value`, and range endpoints use `start` and `end`.

### Generic types that retain identity resolution

These types continue to return themselves unchanged rather than resolving
their generic parameter:

- `Arc<T>` and `std::sync::Weak<T>` when the pointer type is `Send`
- Shared references `&T` when `T: Sync`
- `Cow<'a, B>` when `B: ToOwned + ?Sized + Sync` and its owned type is `Send`
- `AtomicPtr<T>` when pointer atomics are supported by the target
- With the `chrono` feature, `chrono::DateTime<Tz>` where `Tz: TimeZone` and
  `Tz::Offset: Send`; the generic parameter describes its time zone.
- With the `url` feature, `url::Host<S>` where `S: Send`; the parameter is
  part of the host representation.

Atomic scalar types are identity-resolved when supported by the target:
`AtomicBool`, `AtomicI8`, `AtomicI16`, `AtomicI32`, `AtomicI64`, `AtomicIsize`,
`AtomicU8`, `AtomicU16`, `AtomicU32`, `AtomicU64`, and `AtomicUsize`.
`Rc<T>` and `std::rc::Weak<T>` are not implemented because they are not `Send`.

Other identity-resolved external types are `cron::Schedule` with the `cron`
feature; `url::Url` with the `url` feature; and `uuid::Uuid`,
`uuid::NonNilUuid`, `uuid::fmt::Hyphenated`, `uuid::fmt::Simple`,
`uuid::fmt::Urn`, and `uuid::fmt::Braced` with the `uuid` feature.

Generic element types must implement [`ResolveWithContext`](crate::ResolveWithContext).
For multi-item containers, their resolvers must share one context type and that
context must implement `Clone + Send`. Identity resolution remains useful for
values that already have the desired shape; use a custom resolver when a
container needs a different context policy or transformation.
