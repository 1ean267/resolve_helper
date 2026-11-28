/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use super::{
    Path as ErrorPath, ResolutionError, ResolveTarget, ResolveWithContext, Segment, ServiceProvider,
};
use std::{
    any::Any,
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque},
    error::Error,
    ffi::{CStr, CString, OsStr, OsString},
    hash::Hash,
    num::{
        NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize, NonZeroU8,
        NonZeroU16, NonZeroU32, NonZeroU64, NonZeroU128, NonZeroUsize, Saturating, Wrapping,
    },
    ops::{Bound, RangeFrom, RangeInclusive, RangeTo},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock, Weak as ArcWeak, atomic},
    time::{Duration, SystemTime},
};

macro_rules! identity_resolution {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl ResolveTarget<$ty> for $ty {
                type Context = ();

                fn resolve(
                    source: $ty,
                    _context: (),
                    _service_provider: &ServiceProvider,
                ) -> impl Future<Output = Result<Self, ResolutionError>> {
                    std::future::ready(Ok(source))
                }
            }

            impl ResolveWithContext for $ty {
                type Target = $ty;
                type Context = ();
            }
        )+
    };
}

#[cfg(feature = "url")]
macro_rules! generic_identity_resolution {
    ([$($generic:ident),+] $ty:ty) => {
        impl<$($generic: Send),+> ResolveTarget<$ty> for $ty {
            type Context = ();

            fn resolve(
                source: $ty,
                _context: (),
                _service_provider: &ServiceProvider,
            ) -> impl Future<Output = Result<Self, ResolutionError>> {
                std::future::ready(Ok(source))
            }
        }

        impl<$($generic: Send),+> ResolveWithContext for $ty {
            type Target = $ty;
            type Context = ();
        }
    };
}

async fn resolve_child<T>(
    source: T,
    context: T::Context,
    service_provider: &ServiceProvider,
    path_segment: Segment,
) -> Result<T::Target, ResolutionError>
where
    T: ResolveWithContext + Send,
    T::Context: Send,
{
    T::resolve(source, context, service_provider)
        .await
        .map_err(|error| error.with_path_segment(path_segment))
}

identity_resolution!(
    (),
    bool,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    f32,
    f64,
    char,
    String,
    CString,
    OsString,
    PathBuf,
    NonZeroI8,
    NonZeroI16,
    NonZeroI32,
    NonZeroI64,
    NonZeroI128,
    NonZeroIsize,
    NonZeroU8,
    NonZeroU16,
    NonZeroU32,
    NonZeroU64,
    NonZeroU128,
    NonZeroUsize,
    Duration,
    SystemTime,
    std::net::IpAddr,
    std::net::Ipv4Addr,
    std::net::Ipv6Addr,
    std::net::SocketAddr,
    std::net::SocketAddrV4,
    std::net::SocketAddrV6,
);

impl<T, C> ResolveTarget<Option<T>> for Option<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Option<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        match source {
            Some(value) => Ok(Some(T::resolve(value, context, service_provider).await?)),
            None => Ok(None),
        }
    }
}

impl<T, C> ResolveWithContext for Option<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Option<T::Target>;
    type Context = C;
}

impl<T, E, C> ResolveTarget<Result<T, E>> for Result<T::Target, E::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    E: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Result<T, E>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        match source {
            Ok(value) => Ok(Ok(T::resolve(value, context, service_provider).await?)),
            Err(error) => Ok(Err(E::resolve(error, context, service_provider).await?)),
        }
    }
}

impl<T, E, C> ResolveWithContext for Result<T, E>
where
    T: ResolveWithContext<Context = C> + Send,
    E: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Result<T::Target, E::Target>;
    type Context = C;
}

macro_rules! sequence_resolution {
    ($collection:ident $(+ $bound:ident)*) => {
        impl<T, C> ResolveTarget<$collection<T>> for $collection<T::Target>
        where
            T: ResolveWithContext<Context = C> + Send,
            C: Clone + Send,
            T::Target: Send $(+ $bound)*,
        {
            type Context = C;

            async fn resolve(
                source: $collection<T>,
                context: C,
                service_provider: &ServiceProvider,
            ) -> Result<Self, ResolutionError> {
                let mut resolved = Vec::new();
                for (index, item) in source.into_iter().enumerate() {
                    resolved.push(
                        resolve_child(
                            item,
                            context.clone(),
                            service_provider,
                            Segment::Seq { index },
                        )
                        .await?,
                    );
                }
                Ok(resolved.into_iter().collect())
            }
        }

        impl<T, C> ResolveWithContext for $collection<T>
        where
            T: ResolveWithContext<Context = C> + Send,
            C: Clone + Send,
            T::Target: Send $(+ $bound)*,
        {
            type Target = $collection<T::Target>;
            type Context = C;
        }
    };
}

sequence_resolution!(Vec);
sequence_resolution!(VecDeque);
sequence_resolution!(LinkedList);
sequence_resolution!(BinaryHeap + Ord);

macro_rules! set_resolution {
    ($collection:ident, $first_bound:ident $(+ $bound:ident)* $(, $hasher:ident)?) => {
        impl<T, C $(, $hasher)?> ResolveTarget<$collection<T $(, $hasher)?>>
            for $collection<T::Target $(, $hasher)?>
        where
            $($hasher: ::std::hash::BuildHasher + Default + Send,)?
            T: ResolveWithContext<Context = C> + Send,
            C: Clone + Send,
            T::Target: Send + $first_bound $(+ $bound)*,
        {
            type Context = C;

            async fn resolve(
                source: $collection<T $(, $hasher)?>,
                context: C,
                service_provider: &ServiceProvider,
            ) -> Result<Self, ResolutionError> {
                let mut resolved: Self = Default::default();

                for (index, item) in source.into_iter().enumerate() {
                    let item = resolve_child(
                        item,
                        context.clone(),
                        service_provider,
                        Segment::Seq { index },
                    )
                    .await?;

                    if !resolved.insert(item) {
                        return Err(ResolutionError::Conflict {
                            path: ErrorPath::new([Segment::Seq { index }]),
                            message: "multiple values resolved to the same set item".to_owned(),
                        });
                    }
                }
                Ok(resolved)
            }
        }

        impl<T, C $(, $hasher)?> ResolveWithContext for $collection<T $(, $hasher)?>
        where
            $($hasher: ::std::hash::BuildHasher + Default + Send,)?
            T: ResolveWithContext<Context = C> + Send,
            C: Clone + Send,
            T::Target: Send + $first_bound $(+ $bound)*,
        {
            type Target = $collection<T::Target $(, $hasher)?>;
            type Context = C;
        }
    };
}

set_resolution!(BTreeSet, Ord);
set_resolution!(HashSet, Eq + Hash, S);

macro_rules! map_resolution {
    ($collection:ident, $first_bound:ident $(+ $bound:ident)* $(, $hasher:ident)?) => {
        impl<K, V, C $(, $hasher)?> ResolveTarget<$collection<K, V $(, $hasher)?>>
            for $collection<K::Target, V::Target $(, $hasher)?>
        where
            $($hasher: ::std::hash::BuildHasher + Default + Send,)?
            K: ResolveWithContext<Context = C> + Send,
            V: ResolveWithContext<Context = C> + Send,
            C: Clone + Send,
            K::Target: Send + $first_bound $(+ $bound)*,
            V::Target: Send,
        {
            type Context = C;

            async fn resolve(
                source: $collection<K, V $(, $hasher)?>,
                context: C,
                service_provider: &ServiceProvider,
            ) -> Result<Self, ResolutionError> {
                let mut resolved: Self = Default::default();

                for (index, (key, value)) in source.into_iter().enumerate() {
                    let key = resolve_child(
                        key,
                        context.clone(),
                        service_provider,
                        Segment::Map {
                            key: "key".to_owned(),
                        },
                    )
                    .await
                    .map_err(|error| error.with_path_segment(Segment::Seq { index }))?;

                    if resolved.contains_key(&key) {
                        return Err(ResolutionError::Conflict {
                            path: ErrorPath::new([
                                Segment::Seq { index },
                                Segment::Map {
                                    key: "key".to_owned(),
                                },
                            ]),
                            message: "multiple keys resolved to the same map key".to_owned(),
                        });
                    }

                    let value = resolve_child(
                        value,
                        context.clone(),
                        service_provider,
                        Segment::Map {
                            key: "value".to_owned(),
                        },
                    )
                    .await
                    .map_err(|error| error.with_path_segment(Segment::Seq { index }))?;

                    resolved.insert(key, value);
                }

                Ok(resolved)
            }
        }

        impl<K, V, C $(, $hasher)?> ResolveWithContext for $collection<K, V $(, $hasher)?>
        where
            $($hasher: ::std::hash::BuildHasher + Default + Send,)?
            K: ResolveWithContext<Context = C> + Send,
            V: ResolveWithContext<Context = C> + Send,
            C: Clone + Send,
            K::Target: Send + $first_bound $(+ $bound)*,
            V::Target: Send,
        {
            type Target = $collection<K::Target, V::Target $(, $hasher)?>;
            type Context = C;
        }
    };
}

map_resolution!(BTreeMap, Ord);
map_resolution!(HashMap, Eq + Hash, S);

impl<T, C> ResolveTarget<RangeFrom<T>> for RangeFrom<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: RangeFrom<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let start = resolve_child(
            source.start,
            context,
            service_provider,
            Segment::Map {
                key: "start".to_owned(),
            },
        )
        .await?;

        Ok(Self { start })
    }
}

impl<T, C> ResolveWithContext for RangeFrom<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = RangeFrom<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<RangeTo<T>> for RangeTo<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: RangeTo<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let end = resolve_child(
            source.end,
            context,
            service_provider,
            Segment::Map {
                key: "end".to_owned(),
            },
        )
        .await?;

        Ok(Self { end })
    }
}

impl<T, C> ResolveWithContext for RangeTo<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = RangeTo<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<RangeInclusive<T>> for RangeInclusive<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Clone + Send,
    T::Target: Send,
{
    type Context = C;

    async fn resolve(
        source: RangeInclusive<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let (start, end) = source.into_inner();
        let start = resolve_child(
            start,
            context.clone(),
            service_provider,
            Segment::Map {
                key: "start".to_owned(),
            },
        )
        .await?;

        let end = resolve_child(
            end,
            context.clone(),
            service_provider,
            Segment::Map {
                key: "end".to_owned(),
            },
        )
        .await?;

        Ok(Self::new(start, end))
    }
}

impl<T, C> ResolveWithContext for RangeInclusive<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Clone + Send,
    T::Target: Send,
{
    type Target = RangeInclusive<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<Bound<T>> for Bound<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Bound<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        match source {
            Bound::Included(value) => Ok(Self::Included(
                resolve_child(
                    value,
                    context,
                    service_provider,
                    Segment::Enum {
                        variant: "Included".to_owned(),
                    },
                )
                .await?,
            )),
            Bound::Excluded(value) => Ok(Self::Excluded(
                resolve_child(
                    value,
                    context,
                    service_provider,
                    Segment::Enum {
                        variant: "Excluded".to_owned(),
                    },
                )
                .await?,
            )),
            Bound::Unbounded => Ok(Self::Unbounded),
        }
    }
}

impl<T, C> ResolveWithContext for Bound<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Bound<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<Wrapping<T>> for Wrapping<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Wrapping<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self(
            resolve_child(
                source.0,
                context,
                service_provider,
                Segment::Seq { index: 0 },
            )
            .await?,
        ))
    }
}

impl<T, C> ResolveWithContext for Wrapping<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Wrapping<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<Saturating<T>> for Saturating<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Saturating<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self(
            resolve_child(
                source.0,
                context,
                service_provider,
                Segment::Seq { index: 0 },
            )
            .await?,
        ))
    }
}

impl<T, C> ResolveWithContext for Saturating<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Saturating<T::Target>;
    type Context = C;
}

macro_rules! tuple_single_resolution {
    ($source:ident, $resolved:ident) => {
        impl<T, C> ResolveTarget<(T,)> for (<T as ResolveWithContext>::Target,)
        where
            T: ResolveWithContext<Context = C> + Send,
            C: Send,
        {
            type Context = C;

            async fn resolve(
                source: (T,),
                context: C,
                service_provider: &ServiceProvider,
            ) -> Result<Self, ResolutionError> {
                let ($source,) = source;
                let $resolved = resolve_child::<T>(
                    $source,
                    context,
                    service_provider,
                    Segment::Seq { index: 0 },
                )
                .await?;
                Ok(($resolved,))
            }
        }

        impl<T, C> ResolveWithContext for (T,)
        where
            T: ResolveWithContext<Context = C> + Send,
            C: Send,
        {
            type Target = (<T as ResolveWithContext>::Target,);
            type Context = C;
        }
    };
}

tuple_single_resolution!(source_0, resolved_0);

macro_rules! tuple_resolution {
    ($(($ty:ident, $source:ident, $resolved:ident, $index:literal)),+ $(,)?) => {
        impl<C, $($ty),+> ResolveTarget<($($ty,)+)>
            for ($(<$ty as ResolveWithContext>::Target,)+)
        where
            $($ty: ResolveWithContext<Context = C> + Send,)+
            C: Clone + Send,
            $(<$ty as ResolveWithContext>::Target: Send,)+
        {
            type Context = C;

            async fn resolve(
                source: ($($ty,)+),
                context: C,
                service_provider: &ServiceProvider,
            ) -> Result<Self, ResolutionError> {
                let ($($source,)+) = source;
                $(
                    let $resolved = resolve_child::<$ty>(
                        $source,
                        context.clone(),
                        service_provider,
                        Segment::Seq { index: $index },
                    ).await?;
                )+

                Ok(($($resolved,)+))
            }
        }

        impl<C, $($ty),+> ResolveWithContext for ($($ty,)+)
        where
            $($ty: ResolveWithContext<Context = C> + Send,)+
            C: Clone + Send,
            $(<$ty as ResolveWithContext>::Target: Send,)+
        {
            type Target = ($(<$ty as ResolveWithContext>::Target,)+);
            type Context = C;
        }
    };
}

tuple_resolution!((T0, source_0, resolved_0, 0), (T1, source_1, resolved_1, 1));
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9),
    (T10, source_10, resolved_10, 10)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9),
    (T10, source_10, resolved_10, 10),
    (T11, source_11, resolved_11, 11)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9),
    (T10, source_10, resolved_10, 10),
    (T11, source_11, resolved_11, 11),
    (T12, source_12, resolved_12, 12)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9),
    (T10, source_10, resolved_10, 10),
    (T11, source_11, resolved_11, 11),
    (T12, source_12, resolved_12, 12),
    (T13, source_13, resolved_13, 13)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9),
    (T10, source_10, resolved_10, 10),
    (T11, source_11, resolved_11, 11),
    (T12, source_12, resolved_12, 12),
    (T13, source_13, resolved_13, 13),
    (T14, source_14, resolved_14, 14)
);
tuple_resolution!(
    (T0, source_0, resolved_0, 0),
    (T1, source_1, resolved_1, 1),
    (T2, source_2, resolved_2, 2),
    (T3, source_3, resolved_3, 3),
    (T4, source_4, resolved_4, 4),
    (T5, source_5, resolved_5, 5),
    (T6, source_6, resolved_6, 6),
    (T7, source_7, resolved_7, 7),
    (T8, source_8, resolved_8, 8),
    (T9, source_9, resolved_9, 9),
    (T10, source_10, resolved_10, 10),
    (T11, source_11, resolved_11, 11),
    (T12, source_12, resolved_12, 12),
    (T13, source_13, resolved_13, 13),
    (T14, source_14, resolved_14, 14),
    (T15, source_15, resolved_15, 15)
);

impl<T, C, const N: usize> ResolveTarget<[T; N]> for [T::Target; N]
where
    T: ResolveWithContext<Context = C> + Send,
    C: Clone + Send,
    T::Target: Send,
{
    type Context = C;

    async fn resolve(
        source: [T; N],
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        // TODO: Implement this without allocating
        let mut resolved = Vec::with_capacity(N);
        for (index, item) in source.into_iter().enumerate() {
            resolved.push(
                resolve_child(
                    item,
                    context.clone(),
                    service_provider,
                    Segment::Seq { index },
                )
                .await?,
            );
        }

        Ok(resolved
            .try_into()
            .map_err(|_| ())
            .expect("array resolution preserves its length"))
    }
}

impl<T, C, const N: usize> ResolveWithContext for [T; N]
where
    T: ResolveWithContext<Context = C> + Send,
    C: Clone + Send,
    T::Target: Send,
{
    type Target = [T::Target; N];
    type Context = C;
}

macro_rules! identity_pointer {
    ($pointer:ident) => {
        impl<T: ?Sized> ResolveTarget<$pointer<T>> for $pointer<T>
        where
            $pointer<T>: Send,
        {
            type Context = ();

            fn resolve(
                source: $pointer<T>,
                _context: (),
                _service_provider: &ServiceProvider,
            ) -> impl Future<Output = Result<Self, ResolutionError>> {
                std::future::ready(Ok(source))
            }
        }

        impl<T: ?Sized> ResolveWithContext for $pointer<T>
        where
            $pointer<T>: Send,
        {
            type Target = $pointer<T>;
            type Context = ();
        }
    };
}

// Not implemented for Rc and RcWeak, as both are not Send and cannot be used safely across threads.
identity_pointer!(Arc);
identity_pointer!(ArcWeak);

impl<T, C> ResolveTarget<Box<T>> for Box<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Box<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self::new(
            T::resolve(*source, context, service_provider).await?,
        ))
    }
}

impl<T, C> ResolveWithContext for Box<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Box<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<Box<[T]>> for Box<[T::Target]>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Clone + Send,
    T::Target: Send,
{
    type Context = C;

    async fn resolve(
        source: Box<[T]>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let items = source.into_vec();
        let mut resolved = Vec::with_capacity(items.len());
        for (index, item) in items.into_iter().enumerate() {
            resolved.push(
                resolve_child(
                    item,
                    context.clone(),
                    service_provider,
                    Segment::Seq { index },
                )
                .await?,
            );
        }
        Ok(resolved.into_boxed_slice())
    }
}

impl<T, C> ResolveWithContext for Box<[T]>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Clone + Send,
    T::Target: Send,
{
    type Target = Box<[T::Target]>;
    type Context = C;
}

identity_resolution!(
    Box<str>,
    Box<CStr>,
    Box<OsStr>,
    Box<Path>,
    Box<dyn Any + Send>,
    Box<dyn Any + Send + Sync>,
    Box<dyn Error + Send>,
    Box<dyn Error + Send + Sync>,
);

impl<'a, T: ?Sized + Sync> ResolveTarget<&'a T> for &'a T {
    type Context = ();

    fn resolve(
        source: &'a T,
        _context: (),
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Ok(source))
    }
}

impl<'a, T: ?Sized + Sync> ResolveWithContext for &'a T {
    type Target = &'a T;
    type Context = ();
}

impl<B> ResolveTarget<Self> for Cow<'_, B>
where
    B: ToOwned + ?Sized + Sync,
    <B as ToOwned>::Owned: Send,
{
    type Context = ();

    fn resolve(
        source: Self,
        _context: (),
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Ok(source))
    }
}

impl<B> ResolveWithContext for Cow<'_, B>
where
    B: ToOwned + ?Sized + Sync,
    <B as ToOwned>::Owned: Send,
{
    type Target = Self;
    type Context = ();
}

macro_rules! identity_atomic {
    ($atomic:ty) => {
        impl ResolveTarget<$atomic> for $atomic {
            type Context = ();

            fn resolve(
                source: $atomic,
                _context: (),
                _service_provider: &ServiceProvider,
            ) -> impl Future<Output = Result<Self, ResolutionError>> {
                std::future::ready(Ok(source))
            }
        }

        impl ResolveWithContext for $atomic {
            type Target = $atomic;
            type Context = ();
        }
    };
}

#[cfg(target_has_atomic = "8")]
identity_atomic!(atomic::AtomicBool);
#[cfg(target_has_atomic = "8")]
identity_atomic!(atomic::AtomicI8);
#[cfg(target_has_atomic = "16")]
identity_atomic!(atomic::AtomicI16);
#[cfg(target_has_atomic = "32")]
identity_atomic!(atomic::AtomicI32);
#[cfg(target_has_atomic = "64")]
identity_atomic!(atomic::AtomicI64);
#[cfg(target_has_atomic = "ptr")]
identity_atomic!(atomic::AtomicIsize);
#[cfg(target_has_atomic = "8")]
identity_atomic!(atomic::AtomicU8);
#[cfg(target_has_atomic = "16")]
identity_atomic!(atomic::AtomicU16);
#[cfg(target_has_atomic = "32")]
identity_atomic!(atomic::AtomicU32);
#[cfg(target_has_atomic = "64")]
identity_atomic!(atomic::AtomicU64);
#[cfg(target_has_atomic = "ptr")]
identity_atomic!(atomic::AtomicUsize);

#[cfg(target_has_atomic = "ptr")]
impl<T> ResolveTarget<Self> for atomic::AtomicPtr<T> {
    type Context = ();

    fn resolve(
        source: Self,
        _context: (),
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Ok(source))
    }
}

#[cfg(target_has_atomic = "ptr")]
impl<T> ResolveWithContext for atomic::AtomicPtr<T> {
    type Target = Self;
    type Context = ();
}

impl<T, C> ResolveTarget<Mutex<T>> for Mutex<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Mutex<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let value = source
            .into_inner()
            .expect("cannot resolve a poisoned mutex");

        Ok(Self::new(
            T::resolve(value, context, service_provider).await?,
        ))
    }
}

impl<T, C> ResolveWithContext for Mutex<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Mutex<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<RwLock<T>> for RwLock<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: RwLock<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        let value = source
            .into_inner()
            .expect("cannot resolve a poisoned read-write lock");

        Ok(Self::new(
            T::resolve(value, context, service_provider).await?,
        ))
    }
}

impl<T, C> ResolveWithContext for RwLock<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = RwLock<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<Cell<T>> for Cell<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: Cell<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self::new(
            T::resolve(source.into_inner(), context, service_provider).await?,
        ))
    }
}

impl<T, C> ResolveWithContext for Cell<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = Cell<T::Target>;
    type Context = C;
}

impl<T, C> ResolveTarget<RefCell<T>> for RefCell<T::Target>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Context = C;

    async fn resolve(
        source: RefCell<T>,
        context: C,
        service_provider: &ServiceProvider,
    ) -> Result<Self, ResolutionError> {
        Ok(Self::new(
            T::resolve(source.into_inner(), context, service_provider).await?,
        ))
    }
}

impl<T, C> ResolveWithContext for RefCell<T>
where
    T: ResolveWithContext<Context = C> + Send,
    C: Send,
{
    type Target = RefCell<T::Target>;
    type Context = C;
}

#[cfg(feature = "chrono")]
impl<Tz> ResolveTarget<Self> for chrono::DateTime<Tz>
where
    Tz: chrono::TimeZone,
    Tz::Offset: Send,
{
    type Context = ();

    fn resolve(
        source: Self,
        _context: (),
        _service_provider: &ServiceProvider,
    ) -> impl Future<Output = Result<Self, ResolutionError>> {
        std::future::ready(Ok(source))
    }
}

#[cfg(feature = "chrono")]
impl<Tz> ResolveWithContext for chrono::DateTime<Tz>
where
    Tz: chrono::TimeZone,
    Tz::Offset: Send,
{
    type Target = Self;
    type Context = ();
}

#[cfg(feature = "cron")]
identity_resolution!(cron::Schedule);

#[cfg(feature = "url")]
identity_resolution!(url::Url);

#[cfg(feature = "url")]
generic_identity_resolution!([S] url::Host<S>);

#[cfg(feature = "uuid")]
identity_resolution!(
    uuid::Uuid,
    uuid::NonNilUuid,
    uuid::fmt::Hyphenated,
    uuid::fmt::Simple,
    uuid::fmt::Urn,
    uuid::fmt::Braced,
);

#[cfg(test)]
mod tests {
    use super::*;
    use nexustack::inject::ServiceCollection;
    use std::{
        ffi::{CStr, OsStr},
        path::Path,
    };

    struct NotClone(usize);

    impl ResolveTarget<Self> for NotClone {
        type Context = ();

        fn resolve(
            source: Self,
            _context: (),
            _service_provider: &ServiceProvider,
        ) -> impl Future<Output = Result<Self, ResolutionError>> {
            std::future::ready(Ok(source))
        }
    }

    impl ResolveWithContext for NotClone {
        type Target = Self;
        type Context = ();
    }

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct ContextValue(i32);

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct ResolvedContextValue(String);

    #[derive(Clone)]
    struct Prefix(String);

    struct NonCloneContext;
    struct SingleValue;
    struct ResolvedSingleValue;

    impl ResolveTarget<SingleValue> for ResolvedSingleValue {
        type Context = NonCloneContext;

        fn resolve(
            _source: SingleValue,
            _context: NonCloneContext,
            _service_provider: &ServiceProvider,
        ) -> impl Future<Output = Result<Self, ResolutionError>> {
            std::future::ready(Ok(Self))
        }
    }

    impl ResolveWithContext for SingleValue {
        type Target = ResolvedSingleValue;
        type Context = NonCloneContext;
    }

    impl ResolveTarget<ContextValue> for ResolvedContextValue {
        type Context = Prefix;

        fn resolve(
            source: ContextValue,
            context: Prefix,
            _service_provider: &ServiceProvider,
        ) -> impl Future<Output = Result<Self, ResolutionError>> {
            if source.0 < 0 {
                return std::future::ready(Err(ResolutionError::Validation {
                    path: ErrorPath::new([Segment::Map {
                        key: "value".to_owned(),
                    }]),
                    message: "must not be negative".to_owned(),
                }));
            }

            std::future::ready(Ok(Self(format!("{}{}", context.0, source.0))))
        }
    }

    impl ResolveWithContext for ContextValue {
        type Target = ResolvedContextValue;
        type Context = Prefix;
    }

    fn assert_identity<T: ResolveWithContext<Target = T, Context = ()>>() {}

    #[test]
    fn identity_impls_cover_types_without_clone() {
        assert_identity::<String>();
        assert_identity::<bool>();
        assert_identity::<i128>();
        assert_identity::<f64>();
        assert_identity::<Option<Vec<String>>>();
        assert_identity::<Result<String, String>>();
        assert_identity::<(String, u32, bool)>();
        assert_identity::<[String; 32]>();
        assert_identity::<Vec<NotClone>>();
        assert_identity::<Option<NotClone>>();
        assert_identity::<Result<NotClone, NotClone>>();
        assert_identity::<VecDeque<String>>();
        assert_identity::<HashMap<String, u32>>();
        assert_identity::<BTreeMap<String, u32>>();
        assert_identity::<BTreeSet<String>>();
        assert_identity::<HashSet<String>>();
        assert_identity::<BinaryHeap<i32>>();
        assert_identity::<RangeFrom<String>>();
        assert_identity::<RangeTo<String>>();
        assert_identity::<RangeInclusive<String>>();
        assert_identity::<Bound<String>>();
        assert_identity::<Mutex<NotClone>>();
        assert_identity::<RwLock<NotClone>>();
        assert_identity::<Cell<NotClone>>();
        assert_identity::<RefCell<NotClone>>();
        assert_identity::<Box<str>>();
        assert_identity::<Box<CStr>>();
        assert_identity::<Box<OsStr>>();
        assert_identity::<Box<Path>>();
        assert_identity::<Box<dyn Any + Send>>();
        assert_identity::<Box<dyn Any + Send + Sync>>();
        assert_identity::<Box<dyn Error + Send>>();
        assert_identity::<Box<dyn Error + Send + Sync>>();
        assert_identity::<Arc<String>>();
        assert_identity::<ArcWeak<String>>();
        assert_identity::<Cow<'static, str>>();
        assert_identity::<CString>();
        assert_identity::<OsString>();
        assert_identity::<PathBuf>();
        assert_identity::<NonZeroU128>();
        assert_identity::<Wrapping<NotClone>>();
        assert_identity::<Saturating<NotClone>>();
        assert_identity::<Duration>();
        assert_identity::<SystemTime>();
        assert_identity::<std::net::SocketAddr>();
        assert_identity::<&'static str>();
        assert_identity::<&'static [u32]>();
        assert_identity::<&'static CStr>();
        assert_identity::<&'static OsStr>();
        assert_identity::<&'static Path>();
    }

    #[test]
    fn generic_types_associate_their_recursive_target_types() {
        type CustomHasher =
            std::hash::BuildHasherDefault<std::collections::hash_map::DefaultHasher>;

        fn assert_target<Source, Target>()
        where
            Source: ResolveWithContext<Target = Target>,
        {
        }

        assert_target::<Option<ContextValue>, Option<ResolvedContextValue>>();
        assert_target::<
            Result<ContextValue, ContextValue>,
            Result<ResolvedContextValue, ResolvedContextValue>,
        >();
        assert_target::<Vec<ContextValue>, Vec<ResolvedContextValue>>();
        assert_target::<VecDeque<ContextValue>, VecDeque<ResolvedContextValue>>();
        assert_target::<LinkedList<ContextValue>, LinkedList<ResolvedContextValue>>();
        assert_target::<BinaryHeap<ContextValue>, BinaryHeap<ResolvedContextValue>>();
        assert_target::<BTreeSet<ContextValue>, BTreeSet<ResolvedContextValue>>();
        assert_target::<HashSet<ContextValue>, HashSet<ResolvedContextValue>>();
        assert_target::<
            HashSet<ContextValue, CustomHasher>,
            HashSet<ResolvedContextValue, CustomHasher>,
        >();
        assert_target::<
            BTreeMap<ContextValue, ContextValue>,
            BTreeMap<ResolvedContextValue, ResolvedContextValue>,
        >();
        assert_target::<
            HashMap<ContextValue, ContextValue>,
            HashMap<ResolvedContextValue, ResolvedContextValue>,
        >();
        assert_target::<
            HashMap<ContextValue, ContextValue, CustomHasher>,
            HashMap<ResolvedContextValue, ResolvedContextValue, CustomHasher>,
        >();
        assert_target::<(ContextValue, ContextValue), (ResolvedContextValue, ResolvedContextValue)>(
        );
        assert_target::<[ContextValue; 4], [ResolvedContextValue; 4]>();
        assert_target::<Box<ContextValue>, Box<ResolvedContextValue>>();
        assert_target::<Box<[ContextValue]>, Box<[ResolvedContextValue]>>();
        assert_target::<RangeFrom<ContextValue>, RangeFrom<ResolvedContextValue>>();
        assert_target::<RangeTo<ContextValue>, RangeTo<ResolvedContextValue>>();
        assert_target::<RangeInclusive<ContextValue>, RangeInclusive<ResolvedContextValue>>();
        assert_target::<Bound<ContextValue>, Bound<ResolvedContextValue>>();
        assert_target::<Wrapping<ContextValue>, Wrapping<ResolvedContextValue>>();
        assert_target::<Saturating<ContextValue>, Saturating<ResolvedContextValue>>();
        assert_target::<Mutex<ContextValue>, Mutex<ResolvedContextValue>>();
        assert_target::<RwLock<ContextValue>, RwLock<ResolvedContextValue>>();
        assert_target::<Cell<ContextValue>, Cell<ResolvedContextValue>>();
        assert_target::<RefCell<ContextValue>, RefCell<ResolvedContextValue>>();
    }

    #[test]
    fn single_item_generic_types_do_not_require_clone_contexts() {
        fn assert_context<T: ResolveWithContext<Context = NonCloneContext>>() {}

        assert_context::<Option<SingleValue>>();
        assert_context::<Box<SingleValue>>();
        assert_context::<(SingleValue,)>();
    }

    #[tokio::test]
    async fn identity_resolution_moves_non_clone_values() {
        let service_provider = ServiceCollection::new().build();

        let atomic_source = atomic::AtomicUsize::new(42);
        let resolved_atomic = <atomic::AtomicUsize as ResolveTarget<atomic::AtomicUsize>>::resolve(
            atomic_source,
            (),
            &service_provider,
        )
        .await
        .unwrap();
        assert_eq!(resolved_atomic.load(atomic::Ordering::SeqCst), 42);

        let values = vec![NotClone(7)];
        let resolved_values =
            <Vec<NotClone> as ResolveTarget<Vec<NotClone>>>::resolve(values, (), &service_provider)
                .await
                .unwrap();
        assert_eq!(resolved_values[0].0, 7);

        let cell = RefCell::new(NotClone(9));
        let resolved_cell = <RefCell<NotClone> as ResolveTarget<RefCell<NotClone>>>::resolve(
            cell,
            (),
            &service_provider,
        )
        .await
        .unwrap();
        assert_eq!(resolved_cell.into_inner().0, 9);
    }

    #[tokio::test]
    async fn boxed_slices_resolve_each_element_with_cloned_context() {
        let service_provider = ServiceCollection::new().build();
        let values = vec![ContextValue(4), ContextValue(5)].into_boxed_slice();
        let resolved =
            <Box<[ResolvedContextValue]> as ResolveTarget<Box<[ContextValue]>>>::resolve(
                values,
                Prefix("boxed-".to_owned()),
                &service_provider,
            )
            .await
            .unwrap();

        assert_eq!(resolved[0].0, "boxed-4");
        assert_eq!(resolved[1].0, "boxed-5");
    }

    #[tokio::test]
    async fn single_and_multi_value_wrappers_transform_their_contents() {
        let service_provider = ServiceCollection::new().build();

        let option =
            <Option<ResolvedContextValue> as ResolveTarget<Option<ContextValue>>>::resolve(
                Some(ContextValue(1)),
                Prefix("option-".to_owned()),
                &service_provider,
            )
            .await
            .unwrap();
        assert_eq!(option.unwrap().0, "option-1");

        let result = <Result<ResolvedContextValue, ResolvedContextValue> as ResolveTarget<
            Result<ContextValue, ContextValue>,
        >>::resolve(
            Err(ContextValue(2)),
            Prefix("result-".to_owned()),
            &service_provider,
        )
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().0, "result-2");

        let tuple = <(ResolvedContextValue, ResolvedContextValue) as ResolveTarget<(
            ContextValue,
            ContextValue,
        )>>::resolve(
            (ContextValue(3), ContextValue(4)),
            Prefix("tuple-".to_owned()),
            &service_provider,
        )
        .await
        .unwrap();
        assert_eq!(tuple.0.0, "tuple-3");
        assert_eq!(tuple.1.0, "tuple-4");

        let array = <[ResolvedContextValue; 2] as ResolveTarget<[ContextValue; 2]>>::resolve(
            [ContextValue(5), ContextValue(6)],
            Prefix("array-".to_owned()),
            &service_provider,
        )
        .await
        .unwrap();
        assert_eq!(array[0].0, "array-5");
        assert_eq!(array[1].0, "array-6");
    }

    #[tokio::test]
    async fn collections_resolve_items_with_cloned_context_and_nested_paths() {
        let service_provider = ServiceCollection::new().build();
        let values = vec![ContextValue(1), ContextValue(2)];

        let resolved = <Vec<ResolvedContextValue> as ResolveTarget<Vec<ContextValue>>>::resolve(
            values,
            Prefix("item-".to_owned()),
            &service_provider,
        )
        .await
        .unwrap();
        assert_eq!(resolved[0].0, "item-1");
        assert_eq!(resolved[1].0, "item-2");

        let values = vec![ContextValue(3), ContextValue(-1)];
        let error = <Vec<ResolvedContextValue> as ResolveTarget<Vec<ContextValue>>>::resolve(
            values,
            Prefix("item-".to_owned()),
            &service_provider,
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            ResolutionError::Validation { path, .. } if path.to_string() == "[1].value"
        ));

        let values = BTreeMap::from([(ContextValue(-1), ContextValue(4))]);
        let error = <BTreeMap<ResolvedContextValue, ResolvedContextValue> as ResolveTarget<
            BTreeMap<ContextValue, ContextValue>,
        >>::resolve(values, Prefix("map-".to_owned()), &service_provider)
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            ResolutionError::Validation { path, .. } if path.to_string() == "[0].key.value"
        ));

        let entries = BTreeMap::from([(ContextValue(7), ContextValue(8))]);
        let resolved = <BTreeMap<ResolvedContextValue, ResolvedContextValue> as ResolveTarget<
            BTreeMap<ContextValue, ContextValue>,
        >>::resolve(entries, Prefix("map-".to_owned()), &service_provider)
        .await
        .unwrap();
        let (key, value) = resolved.into_iter().next().unwrap();
        assert_eq!(key.0, "map-7");
        assert_eq!(value.0, "map-8");
    }
}
