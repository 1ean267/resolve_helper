/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use crate::ast;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{ext::IdentExt as _, parse_quote};

pub fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let parsed = syn::parse2::<syn::DeriveInput>(input)?;
    let ast = ast::Container::parse(parsed)?;
    let generated = expand_input(&ast);

    Ok(quote! {
        const _: () = {
            #generated
        };
    })
}

fn expand_input(ast: &ast::Container) -> TokenStream {
    let target_ident = format_ident!("{}Resolved", ast.ident.unraw());
    let mut target_generics = ast.generics.clone();
    add_field_bounds(ast, &mut target_generics);

    let (impl_generics, ty_generics, where_clause) = target_generics.split_for_impl();
    let target_declaration = target_declaration(ast, &target_ident, &impl_generics, where_clause);
    let context_type = context_type(ast);
    let (context_bindings, context_unpack) = context_bindings(ast);
    let source_type = &ast.ident;
    let resolve_body = resolution_body(ast, source_type, &target_ident, &context_bindings);
    let source_type_for_resolved = quote!(#source_type #ty_generics);

    quote! {
        #target_declaration

        impl #impl_generics ::resolve_helper::ResolveWithContext
            for #source_type #ty_generics #where_clause
        {
            type Target = #target_ident #ty_generics;
            type Context = #context_type;
        }

        impl #impl_generics ::resolve_helper::ResolveTarget<#source_type_for_resolved>
            for #target_ident #ty_generics #where_clause
        {
            type Context = #context_type;

            async fn resolve(
                __resolve_source: #source_type_for_resolved,
                __resolve_context: Self::Context,
                __resolve_service_provider: &::nexustack::inject::ServiceProvider,
            ) -> ::core::result::Result<Self, ::resolve_helper::ResolutionError> {
                #context_unpack
                #resolve_body
            }
        }
    }
}

fn add_field_bounds(ast: &ast::Container, generics: &mut syn::Generics) {
    let where_clause = generics.make_where_clause();
    for fields in ast.field_sets() {
        for field in fields.fields() {
            if field.skip() {
                continue;
            }

            let ty = &field.ty;
            if let Some(target) = &field.target {
                where_clause
                    .predicates
                    .push(parse_quote!(#target: ::resolve_helper::ResolveTarget<#ty>));
            } else {
                where_clause
                    .predicates
                    .push(parse_quote!(#ty: ::resolve_helper::ResolveWithContext));
            }

            if let Some(ast::Context::FromField(context_from)) = &field.context {
                let context_field = fields.find_field(&context_from.ident).expect(
                    "context field is part of the struct, as checked while parsing the ast",
                );
                let context_field_ty = &context_field.ty;
                let context_ty = resolver_context_type(field);

                where_clause.predicates.push(parse_quote!(
                    for<'__resolve_context> &'__resolve_context #context_field_ty:
                        ::core::convert::Into<#context_ty>
                ));
            }
        }
    }
}

fn target_declaration(
    ast: &ast::Container,
    target_ident: &syn::Ident,
    impl_generics: &syn::ImplGenerics<'_>,
    where_clause: Option<&syn::WhereClause>,
) -> TokenStream {
    match &ast.data {
        ast::ContainerData::Struct(fields) => {
            let target_fields = target_field_declarations(fields);

            match fields {
                ast::FieldsShape::Named(_) => {
                    quote!(pub struct #target_ident #impl_generics #where_clause { #(#target_fields),* })
                }
                ast::FieldsShape::Unnamed(_) => {
                    quote!(pub struct #target_ident #impl_generics ( #(#target_fields),* ) #where_clause;)
                }
                ast::FieldsShape::Unit => {
                    quote!(pub struct #target_ident #impl_generics #where_clause;)
                }
            }
        }
        ast::ContainerData::Enum(variants) => {
            let declarations = variants.iter().map(|variant| {
                let ident = &variant.ident;
                let fields = target_field_declarations(&variant.fields);

                match &variant.fields {
                    ast::FieldsShape::Named(_) => quote!(#ident { #(#fields),* }),
                    ast::FieldsShape::Unnamed(_) => quote!(#ident ( #(#fields),* )),
                    ast::FieldsShape::Unit => quote!(#ident),
                }
            });

            quote!(pub enum #target_ident #impl_generics #where_clause { #(#declarations),* })
        }
    }
}

fn context_bindings(ast: &ast::Container) -> (Vec<syn::Ident>, TokenStream) {
    let context_fields_count = ast
        .all_fields()
        .filter(|field| matches!(field.context, Some(ast::Context::Inherit)))
        .count();
    let context_bindings: Vec<_> = (0..context_fields_count)
        .map(|index| {
            format_ident!(
                "__resolve_with_context_{}",
                index,
                span = Span::mixed_site()
            )
        })
        .collect();

    let context_unpack = if context_bindings.is_empty() {
        quote!()
    } else {
        quote! {
            let (#(#context_bindings,)*) = __resolve_context;
        }
    };

    (context_bindings, context_unpack)
}

fn resolution_body(
    ast: &ast::Container,
    source_type: &syn::Ident,
    target_ident: &syn::Ident,
    context_bindings: &[syn::Ident],
) -> TokenStream {
    match &ast.data {
        ast::ContainerData::Struct(fields) => {
            let source_bindings: Vec<_> = fields
                .fields()
                .iter()
                .enumerate()
                .map(|(index, _)| {
                    format_ident!(
                        "__resolve_source_field_{}",
                        index,
                        span = Span::mixed_site()
                    )
                })
                .collect();

            let source_pattern = match fields {
                ast::FieldsShape::Named(fields) => {
                    let bindings = fields.iter().zip(&source_bindings).map(|(field, binding)| {
                        let ident = field.source_ident().expect("named struct field");
                        quote!(#ident: #binding)
                    });
                    quote!(#source_type { #(#bindings),* })
                }
                ast::FieldsShape::Unnamed(_) => quote!(#source_type ( #(#source_bindings),* )),
                ast::FieldsShape::Unit => quote!(#source_type),
            };

            let source_values = source_bindings
                .iter()
                .map(|binding| quote!(#binding))
                .collect::<Vec<_>>();

            let mut binding_index = 0;
            let (resolutions, initializer) = field_resolutions(
                fields,
                &source_values,
                context_bindings,
                &mut binding_index,
                None,
            );

            let resolved_target = match fields {
                ast::FieldsShape::Named(_) => quote!(#target_ident { #(#initializer),* }),
                ast::FieldsShape::Unnamed(_) => quote!(#target_ident ( #(#initializer),* )),
                ast::FieldsShape::Unit => quote!(#target_ident),
            };
            quote! {
                let #source_pattern = __resolve_source;
                #resolutions
                Ok(#resolved_target)
            }
        }
        ast::ContainerData::Enum(variants) => {
            let mut binding_index = 0;
            let arms = variants
                .iter()
                .enumerate()
                .map(|(variant_index, variant)| {
                    enum_resolution_arm(
                        variant,
                        variant_index,
                        source_type,
                        target_ident,
                        context_bindings,
                        &mut binding_index,
                    )
                })
                .collect::<Vec<_>>();
            quote! {
                match __resolve_source {
                    #(#arms),*
                }
            }
        }
    }
}

fn target_field_declarations(fields: &ast::FieldsShape) -> Vec<TokenStream> {
    fields
        .fields()
        .iter()
        .filter(|field| !field.skip())
        .map(|field| {
            let visibility = &field.visibility;
            let target_ty = target_type(field);

            field.target_ident().map_or_else(
                || quote!(#visibility #target_ty),
                |target_ident| quote!(#visibility #target_ident: #target_ty),
            )
        })
        .collect()
}

fn context_type(ast: &ast::Container) -> TokenStream {
    let field_contexts = ast
        .all_fields()
        .filter(|field| matches!(field.context, Some(ast::Context::Inherit)))
        .map(resolver_context_type)
        .collect::<Vec<_>>();

    if field_contexts.is_empty() {
        quote!(())
    } else {
        quote!((#(#field_contexts,)*))
    }
}

fn target_type(field: &ast::Field) -> TokenStream {
    field.target.as_ref().map_or_else(
        || {
            let ty = &field.ty;

            quote!(<#ty as ::resolve_helper::ResolveWithContext>::Target)
        },
        |target| quote!(#target),
    )
}

fn resolver_context_type(field: &ast::Field) -> TokenStream {
    let ty = &field.ty;

    field.target.as_ref().map_or_else(
        || quote!(<#ty as ::resolve_helper::ResolveWithContext>::Context),
        |target| quote!(<#target as ::resolve_helper::ResolveTarget<#ty>>::Context),
    )
}

fn field_resolutions(
    fields: &ast::FieldsShape,
    source_values: &[TokenStream],
    context_bindings: &[syn::Ident],
    binding_index: &mut usize,
    enum_variant: Option<&syn::Ident>,
) -> (TokenStream, Vec<TokenStream>) {
    let mut resolutions = Vec::new();
    let mut initializer = Vec::new();
    let mut context_initializers = Vec::new();
    let mut context_values = Vec::new();

    for (index, field) in fields.fields().iter().enumerate() {
        let context_argument = match &field.context {
            Some(ast::Context::Inherit) => {
                let binding = context_bindings
                    .get(*binding_index)
                    .expect("internal error: missing inherited context binding");

                *binding_index += 1;
                quote!(#binding)
            }
            Some(ast::Context::None) | None => quote!(()),
            Some(ast::Context::FromField(context_from)) => {
                let context_index = fields.field_index(&context_from.ident).expect(
                    "context field is part of the struct, as checked while parsing the ast",
                );
                let context_value = &source_values[context_index];
                quote!(::core::convert::Into::into(&#context_value))
            }
        };

        let context_value = format_ident!(
            "__resolve_context_field_{}",
            index,
            span = Span::mixed_site()
        );

        context_initializers.push(quote! {
            let #context_value = #context_argument;
        });

        context_values.push(context_value);
    }

    for (index, field) in fields.fields().iter().enumerate() {
        if field.skip() {
            continue;
        }

        let ty = &field.ty;
        let path_segment = path_segment(field);
        let error_path = enum_variant.map_or_else(
            || {
                quote! {
                    .map_err(|error| error.with_path_segment(#path_segment))?
                }
            },
            |variant| {
                let variant = variant.unraw().to_string();
                quote! {
                    .map_err(|error| error
                        .with_path_segment(#path_segment)
                        .with_path_segment(::resolve_helper::Segment::Enum {
                            variant: #variant.to_owned(),
                        }))?
                }
            },
        );
        let resolved_field = format_ident!("__resolve_field_{}", index, span = Span::mixed_site());
        let source_value = &source_values[index];
        let context_value = &context_values[index];
        let resolve_call = field.target.as_ref().map_or_else(
            || {
                quote! {
                    <#ty as ::resolve_helper::ResolveWithContext>::resolve(
                        #source_value,
                        #context_value,
                        __resolve_service_provider,
                    )
                }
            },
            |target| {
                quote! {
                    <#target as ::resolve_helper::ResolveTarget<#ty>>::resolve(
                        #source_value,
                        #context_value,
                        __resolve_service_provider,
                    )
                }
            },
        );

        resolutions.push(quote! {
            let #resolved_field = #resolve_call
                .await
                #error_path;
        });

        initializer.push(field.target_ident().map_or_else(
            || quote!(#resolved_field),
            |target_ident| quote!(#target_ident: #resolved_field),
        ));
    }

    (
        quote!(#(#context_initializers)* #(#resolutions)*),
        initializer,
    )
}

fn path_segment(field: &ast::Field) -> TokenStream {
    match &field.path_segment {
        ast::PathSegment::Field(key) => {
            quote!(::resolve_helper::Segment::Map { key: #key.to_owned() })
        }
        ast::PathSegment::Index(index) => {
            quote!(::resolve_helper::Segment::Seq { index: #index })
        }
    }
}

fn enum_resolution_arm(
    variant: &ast::Variant,
    variant_index: usize,
    source_type: &syn::Ident,
    target_type: &syn::Ident,
    context_bindings: &[syn::Ident],
    binding_index: &mut usize,
) -> TokenStream {
    let variant_ident = &variant.ident;
    let mut source_values = Vec::new();

    let source_pattern = match &variant.fields {
        ast::FieldsShape::Named(fields) => {
            let bindings = fields.iter().enumerate().map(|(field_index, field)| {
                let ident = field.source_ident().expect("named variant field");
                let binding = format_ident!(
                    "__resolve_source_{}_{}",
                    variant_index,
                    field_index,
                    span = Span::mixed_site()
                );

                source_values.push(quote!(#binding));
                quote!(#ident: #binding)
            });

            quote!(#source_type::#variant_ident { #(#bindings),* })
        }
        ast::FieldsShape::Unnamed(fields) => {
            let bindings = fields.iter().enumerate().map(|(field_index, _)| {
                let binding = format_ident!(
                    "__resolve_source_{}_{}",
                    variant_index,
                    field_index,
                    span = Span::mixed_site()
                );

                source_values.push(quote!(#binding));
                binding
            });

            quote!(#source_type::#variant_ident ( #(#bindings),* ))
        }
        ast::FieldsShape::Unit => quote!(#source_type::#variant_ident),
    };

    let (resolutions, initializer) = field_resolutions(
        &variant.fields,
        &source_values,
        context_bindings,
        binding_index,
        Some(variant_ident),
    );

    let resolved_variant = match &variant.fields {
        ast::FieldsShape::Named(_) => quote!(#target_type::#variant_ident { #(#initializer),* }),
        ast::FieldsShape::Unnamed(_) => quote!(#target_type::#variant_ident ( #(#initializer),* )),
        ast::FieldsShape::Unit => quote!(#target_type::#variant_ident),
    };

    quote! {
        #source_pattern => {
            #resolutions
            Ok(#resolved_variant)
        }
    }
}
