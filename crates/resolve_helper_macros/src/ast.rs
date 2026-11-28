/*
 * This file is part of the resolve_helper (https://github.com/1ean267/resolve_helper) distribution.
 *
 * Copyright (c) Cato Truetschel and contributors. All rights reserved.
 * Licensed under the Apache 2.0 license. See LICENSE file in the project root for details.
 */

use either::Either;
use proc_macro2::Span;
use syn::ext::IdentExt as _;

pub struct Container {
    pub ident: syn::Ident,
    pub generics: syn::Generics,
    pub data: ContainerData,
}

impl Container {
    pub fn field_sets(&self) -> impl Iterator<Item = &FieldsShape> + '_ {
        match &self.data {
            ContainerData::Struct(fields) => Either::Left(std::iter::once(fields)),
            ContainerData::Enum(variants) => {
                Either::Right(variants.iter().map(|variant| &variant.fields))
            }
        }
    }

    pub fn all_fields(&self) -> impl Iterator<Item = &Field> + '_ {
        self.field_sets().flat_map(|fields| fields.fields().iter())
    }

    pub fn parse(input: syn::DeriveInput) -> syn::Result<Self> {
        for attr in &input.attrs {
            if attr.path().is_ident("resolve") {
                return Err(syn::Error::new_spanned(
                    attr,
                    "resolve is only valid on fields",
                ));
            }
        }

        let ident = input.ident;
        let data = match input.data {
            syn::Data::Struct(data) => {
                let fields = parse_fields(data.fields)?;
                validate_context_fields(&fields)?;
                ContainerData::Struct(fields)
            }
            syn::Data::Enum(data) => ContainerData::Enum(
                data.variants
                    .into_iter()
                    .map(|variant| {
                        for attr in &variant.attrs {
                            if attr.path().is_ident("resolve") {
                                return Err(syn::Error::new_spanned(
                                    attr,
                                    "resolve is only valid on fields",
                                ));
                            }
                        }

                        let fields = parse_fields(variant.fields)?;
                        validate_context_fields(&fields)?;

                        Ok(Variant {
                            ident: variant.ident,
                            fields,
                        })
                    })
                    .collect::<syn::Result<_>>()?,
            ),
            syn::Data::Union(data) => {
                return Err(syn::Error::new_spanned(
                    data.union_token,
                    "ResolveWithContext cannot be derived for unions",
                ));
            }
        };

        Ok(Self {
            ident,
            generics: input.generics,
            data,
        })
    }
}

pub enum ContainerData {
    Struct(FieldsShape),
    Enum(Vec<Variant>),
}

pub struct Variant {
    pub ident: syn::Ident,
    pub fields: FieldsShape,
}

pub enum FieldsShape {
    Named(Vec<Field>),
    Unnamed(Vec<Field>),
    Unit,
}

impl FieldsShape {
    pub fn fields(&self) -> &[Field] {
        match self {
            Self::Named(fields) | Self::Unnamed(fields) => fields,
            Self::Unit => &[],
        }
    }

    pub fn find_field<'a>(&'a self, ident: &syn::Ident) -> Option<&'a Field> {
        self.field_index(ident)
            .and_then(|index| self.fields().get(index))
    }

    pub fn field_index(&self, ident: &syn::Ident) -> Option<usize> {
        let ident = ident.unraw().to_string();
        self.fields().iter().position(|field| {
            field
                .ident
                .as_ref()
                .is_some_and(|field_ident| field_ident.unraw() == ident)
        })
    }
}

pub enum Context {
    None,
    Inherit,
    FromField(ContextFrom),
}

pub enum PathSegment {
    Field(String),
    Index(usize),
}

pub struct Field {
    ident: Option<syn::Ident>,
    pub ty: syn::Type,
    pub visibility: syn::Visibility,
    pub context: Option<Context>,
    pub target: Option<syn::Type>,
    skip: Option<bool>,
    rename: Option<syn::Ident>,
    pub path_segment: PathSegment,
}

impl Field {
    pub const fn source_ident(&self) -> Option<&syn::Ident> {
        self.ident.as_ref()
    }

    pub fn target_ident(&self) -> Option<&syn::Ident> {
        self.ident
            .as_ref()
            .map(|ident| self.rename.as_ref().unwrap_or(ident))
    }

    pub fn skip(&self) -> bool {
        self.skip.unwrap_or(false)
    }
}

pub struct ContextFrom {
    pub ident: syn::Ident,
    pub span: Span,
}

fn parse_fields(fields: syn::Fields) -> syn::Result<FieldsShape> {
    match fields {
        syn::Fields::Named(fields) => Ok(FieldsShape::Named(
            fields
                .named
                .into_iter()
                .map(|field| {
                    let ident = field
                        .ident
                        .as_ref()
                        .ok_or_else(|| {
                            syn::Error::new_spanned(&field, "expected a named struct field")
                        })?
                        .clone();
                    let segment = PathSegment::Field(ident.unraw().to_string());
                    parse_field(field, Some(ident), segment)
                })
                .collect::<syn::Result<_>>()?,
        )),
        syn::Fields::Unnamed(fields) => Ok(FieldsShape::Unnamed(
            fields
                .unnamed
                .into_iter()
                .enumerate()
                .map(|(index, field)| {
                    let parsed = parse_field(field, None, PathSegment::Index(index))?;
                    if let Some(rename) = &parsed.rename {
                        return Err(syn::Error::new_spanned(
                            rename,
                            "`rename` is only valid on named fields",
                        ));
                    }
                    Ok(parsed)
                })
                .collect::<syn::Result<_>>()?,
        )),
        syn::Fields::Unit => Ok(FieldsShape::Unit),
    }
}

fn validate_context_fields(fields: &FieldsShape) -> syn::Result<()> {
    for field in fields.fields() {
        if let Some(Context::FromField(context_from)) = &field.context {
            let context_field_name = context_from.ident.unraw().to_string();
            let is_present = fields.fields().iter().any(|candidate| {
                candidate
                    .ident
                    .as_ref()
                    .is_some_and(|ident| ident.unraw() == context_field_name)
            });

            if !is_present {
                return Err(syn::Error::new(
                    context_from.span,
                    format!(
                        "context field `{context_field_name}` is not part of this struct or enum variant"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn parse_field(
    field: syn::Field,
    ident: Option<syn::Ident>,
    path_segment: PathSegment,
) -> syn::Result<Field> {
    let mut context = None;
    let mut target = None;
    let mut skip = None;
    let mut rename = None;

    for attr in &field.attrs {
        if attr.path().is_ident("resolve") {
            parse_resolve_attribute(attr, &mut context, &mut target, &mut skip, &mut rename)?;
        }
    }

    Ok(Field {
        ident,
        ty: field.ty,
        visibility: field.vis,
        context,
        target,
        skip,
        rename,
        path_segment,
    })
}

fn parse_resolve_attribute(
    attr: &syn::Attribute,
    context: &mut Option<Context>,
    target: &mut Option<syn::Type>,
    skip: &mut Option<bool>,
    rename: &mut Option<syn::Ident>,
) -> syn::Result<()> {
    attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("skip") {
            parse_skip(
                &meta,
                context.as_ref(),
                target.as_ref(),
                skip,
                rename.as_ref(),
            )?;
        } else if *skip == Some(true) {
            return Err(meta.error(
                "`skip` cannot be combined with `context`, `context_from`, `target`, or `rename`",
            ));
        } else if meta.path.is_ident("context") {
            parse_context(&meta, context)?;
        } else if meta.path.is_ident("context_from") {
            parse_context_from(&meta, context)?;
        } else if meta.path.is_ident("target") {
            parse_target(&meta, target)?;
        } else if meta.path.is_ident("rename") {
            parse_rename(&meta, rename)?;
        } else {
            return Err(meta.error(
                "expected `context`, `context_from = \"field\"`, `target = \"type\"`, `skip`, or `rename = \"field\"`",
            ));
        }
        Ok(())
    })?;

    Ok(())
}

fn parse_skip(
    meta: &syn::meta::ParseNestedMeta<'_>,
    context: Option<&Context>,
    target: Option<&syn::Type>,
    skip: &mut Option<bool>,
    rename: Option<&syn::Ident>,
) -> syn::Result<()> {
    if skip.is_some() {
        return Err(meta.error("duplicate `skip` option"));
    }

    let enabled = parse_boolean_option(meta)?;
    if enabled && (context.is_some() || target.is_some() || rename.is_some()) {
        return Err(meta.error(
            "`skip` cannot be combined with `context`, `context_from`, `target`, or `rename`",
        ));
    }

    *skip = Some(enabled);
    Ok(())
}

fn parse_context(
    meta: &syn::meta::ParseNestedMeta<'_>,
    context: &mut Option<Context>,
) -> syn::Result<()> {
    match context {
        Some(Context::None | Context::Inherit) => {
            return Err(meta.error("duplicate `context` option"));
        }
        Some(Context::FromField(_)) => {
            return Err(meta.error("`context` and `context_from` cannot both be specified"));
        }
        None => {}
    }

    *context = Some(if parse_boolean_option(meta)? {
        Context::Inherit
    } else {
        Context::None
    });
    Ok(())
}

fn parse_boolean_option(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<bool> {
    if !meta.input.peek(syn::Token![=]) {
        return Ok(true);
    }

    let value: syn::LitStr = meta.value()?.parse()?;
    match value.value().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(syn::Error::new(
            value.span(),
            "expected `\"true\"` or `\"false\"`",
        )),
    }
}

fn parse_context_from(
    meta: &syn::meta::ParseNestedMeta<'_>,
    context: &mut Option<Context>,
) -> syn::Result<()> {
    match context {
        Some(Context::None | Context::Inherit) => {
            return Err(meta.error("`context` and `context_from` cannot both be specified"));
        }
        Some(Context::FromField(_)) => {
            return Err(meta.error("duplicate `context_from` option"));
        }
        None => {}
    }

    let value: syn::LitStr = meta.value()?.parse()?;
    let ident = syn::parse_str::<syn::Ident>(&value.value())
        .map_err(|_| syn::Error::new(value.span(), "expected a struct field name string"))?;
    *context = Some(Context::FromField(ContextFrom {
        ident,
        span: value.span(),
    }));
    Ok(())
}

fn parse_target(
    meta: &syn::meta::ParseNestedMeta<'_>,
    target: &mut Option<syn::Type>,
) -> syn::Result<()> {
    if target.is_some() {
        return Err(meta.error("duplicate `target` option"));
    }

    let value: syn::LitStr = meta.value()?.parse()?;
    *target = Some(
        syn::parse_str::<syn::Type>(&value.value()).map_err(|error| {
            syn::Error::new(value.span(), format!("invalid target type: {error}"))
        })?,
    );
    Ok(())
}

fn parse_rename(
    meta: &syn::meta::ParseNestedMeta<'_>,
    rename: &mut Option<syn::Ident>,
) -> syn::Result<()> {
    if rename.is_some() {
        return Err(meta.error("duplicate `rename` option"));
    }

    let value: syn::LitStr = meta.value()?.parse()?;
    *rename = Some(
        syn::parse_str::<syn::Ident>(&value.value())
            .map_err(|_| syn::Error::new(value.span(), "expected a valid Rust field name"))?,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Container, ContainerData, Context, FieldsShape};
    use syn::parse_str;

    fn named_struct_fields(source: &str) -> Vec<super::Field> {
        let input = Container::parse(parse_str(source).unwrap()).unwrap();
        let ContainerData::Struct(FieldsShape::Named(fields)) = input.data else {
            panic!("expected a named struct");
        };
        fields
    }

    #[test]
    fn parses_context_markers_on_struct_fields() {
        let fields = named_struct_fields("struct Command { #[resolve(context)] value: Value }");
        assert!(matches!(fields[0].context.as_ref(), Some(Context::Inherit)));
    }

    #[test]
    fn parses_string_true_as_inherited_context() {
        let fields =
            named_struct_fields("struct Command { #[resolve(context = \"true\")] value: Value }");
        assert!(matches!(fields[0].context.as_ref(), Some(Context::Inherit)));
    }

    #[test]
    fn false_context_is_unset() {
        let fields =
            named_struct_fields("struct Command { #[resolve(context = \"false\")] value: Value }");
        assert!(matches!(fields[0].context.as_ref(), Some(Context::None)));
    }

    #[test]
    fn unspecified_context_remains_none() {
        let fields = named_struct_fields("struct Command { value: Value }");
        assert!(fields[0].context.is_none());
    }

    #[test]
    fn false_context_still_conflicts_with_other_context_options() {
        let with_context =
            parse_str("struct Command { #[resolve(context = \"false\", context)] value: Value }")
                .unwrap();
        let with_context_from = parse_str(
            "struct Command { #[resolve(context = \"false\", context_from = \"other\")] value: Value, other: String }",
        )
        .unwrap();
        assert!(Container::parse(with_context).is_err());
        assert!(Container::parse(with_context_from).is_err());
    }

    #[test]
    fn rejects_invalid_context_boolean_strings() {
        let input =
            parse_str("struct Command { #[resolve(context = \"yes\")] value: Value }").unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn parses_context_from_field() {
        let fields = named_struct_fields(
            "struct Command { #[resolve(context_from = \"email\")] name: Name, email: String }",
        );
        let Some(Context::FromField(context_from)) = fields[0].context.as_ref() else {
            panic!("expected a context-from field");
        };
        assert_eq!(context_from.ident.to_string(), "email");
    }

    #[test]
    fn parses_custom_target_type() {
        use quote::ToTokens;

        let fields = named_struct_fields(
            "struct Command { #[resolve(target = \"ResolvedName\")] name: String }",
        );
        assert_eq!(
            fields[0]
                .target
                .as_ref()
                .unwrap()
                .to_token_stream()
                .to_string(),
            "ResolvedName"
        );
    }

    #[test]
    fn parses_skip_and_rename_options() {
        let fields = named_struct_fields(
            "struct Command { #[resolve(skip)] omitted: Value, #[resolve(skip = \"true\")] also_omitted: Value, #[resolve(skip = \"false\", context, rename = \"renamed\")] value: Value }",
        );
        assert_eq!(fields[0].skip, Some(true));
        assert_eq!(fields[1].skip, Some(true));
        assert_eq!(fields[2].skip, Some(false));
        assert!(matches!(fields[2].context.as_ref(), Some(Context::Inherit)));
        assert_eq!(
            fields[2]
                .rename
                .as_ref()
                .map(syn::Ident::to_string)
                .as_deref(),
            Some("renamed")
        );
    }

    #[test]
    fn rejects_invalid_skip_boolean_strings() {
        for value in ["yes", ""] {
            let input = parse_str(&format!(
                "struct Command {{ #[resolve(skip = \"{value}\")] value: String }}"
            ))
            .unwrap();
            assert!(Container::parse(input).is_err());
        }

        let input = parse_str("struct Command { #[resolve(skip = true)] value: String }").unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_skip_with_other_options() {
        let attributes = [
            "#[resolve(skip, context)]",
            "#[resolve(context, skip)]",
            "#[resolve(skip, context_from = \"source\")]",
            "#[resolve(target = \"Target\", skip)]",
            "#[resolve(skip, rename = \"renamed\")]",
            "#[resolve(rename = \"renamed\", skip)]",
            "#[resolve(skip)] #[resolve(rename = \"renamed\")]",
            "#[resolve(skip = \"false\", skip = \"false\")]",
        ];

        for attribute in attributes {
            let input = parse_str(&format!(
                "struct Command {{ {attribute} value: String, source: String }}"
            ))
            .unwrap();
            assert!(
                Container::parse(input).is_err(),
                "accepted incompatible attribute: {attribute}"
            );
        }
    }

    #[test]
    fn rejects_rename_on_tuple_fields() {
        let input = parse_str("struct Command(#[resolve(rename = \"renamed\")] String);").unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_duplicate_rename_options() {
        let input = parse_str(
            "struct Command { #[resolve(rename = \"first\", rename = \"second\")] value: String }",
        )
        .unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_duplicate_custom_target_types() {
        let input = parse_str(
            "struct Command { #[resolve(target = \"A\", target = \"B\")] value: String }",
        )
        .unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_both_context_options() {
        let input = parse_str(
            "struct Command { #[resolve(context, context_from = \"email\")] name: Name, email: String }",
        )
        .unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_unknown_context_fields() {
        let input = parse_str("struct Command { #[resolve(context_from = \"email\")] name: Name }")
            .unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn parses_struct_and_all_enum_variant_shapes() {
        let input =
            parse_str("enum Command { Create { name: String }, Update(String), Delete }").unwrap();
        let parsed = Container::parse(input).unwrap();
        let ContainerData::Enum(variants) = parsed.data else {
            panic!("expected an enum");
        };
        assert_eq!(variants.len(), 3);
        assert!(matches!(variants[0].fields, FieldsShape::Named(_)));
        assert!(matches!(variants[1].fields, FieldsShape::Unnamed(_)));
        assert!(matches!(variants[2].fields, FieldsShape::Unit));
    }

    #[test]
    fn validates_context_from_within_each_enum_variant() {
        let input = parse_str(
            "enum Command { Create { #[resolve(context_from = \"email\")] name: String }, Update { email: String } }",
        )
        .unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_unions() {
        let input = parse_str("union Command { value: u32 }").unwrap();
        assert!(Container::parse(input).is_err());
    }

    #[test]
    fn rejects_invalid_context_attributes() {
        let input = parse_str("struct Command { #[resolve(other)] value: Value }").unwrap();
        assert!(Container::parse(input).is_err());
    }
}
