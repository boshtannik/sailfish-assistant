use proc_macro::TokenStream;
use quote::quote;
use syn::punctuated::Punctuated;
use syn::{
    parse_macro_input, Attribute, Error, Expr, ExprArray, ExprLit, FnArg, Item, ItemFn, ItemMod,
    Lit, Meta, Token,
};

#[derive(Default)]
struct PluginAttrs {
    id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    license: Option<String>,
    entry: Option<String>,
    contract: Option<String>,
    architectures: Option<Vec<String>>,
    permissions: Option<Vec<String>>,
}

#[derive(Default)]
struct ToolAttrs {
    name: Option<String>,
    description: Option<String>,
    risk: Option<String>,
    permissions: Option<Vec<String>>,
    read_only: Option<bool>,
    destructive: Option<bool>,
    idempotent: Option<bool>,
    open_world: Option<bool>,
}

fn expr_string(expr: &Expr) -> syn::Result<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Str(value),
            ..
        }) => Ok(value.value()),
        other => Err(Error::new_spanned(other, "expected a string literal")),
    }
}

fn expr_bool(expr: &Expr) -> syn::Result<bool> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Bool(value),
            ..
        }) => Ok(value.value),
        other => Err(Error::new_spanned(other, "expected a boolean literal")),
    }
}

fn permission_path(value: &str) -> syn::Result<proc_macro2::TokenStream> {
    use assistant_contract::Permission;
    match Permission::parse(value) {
        Some(Permission::TimersRead) => Ok(quote!(::assistant_wasm_sdk::Permission::TimersRead)),
        Some(Permission::TimersWrite) => Ok(quote!(::assistant_wasm_sdk::Permission::TimersWrite)),
        Some(Permission::AlarmsRead) => Ok(quote!(::assistant_wasm_sdk::Permission::AlarmsRead)),
        Some(Permission::AlarmsWrite) => Ok(quote!(::assistant_wasm_sdk::Permission::AlarmsWrite)),
        Some(Permission::NotesRead) => Ok(quote!(::assistant_wasm_sdk::Permission::NotesRead)),
        Some(Permission::NotesWrite) => Ok(quote!(::assistant_wasm_sdk::Permission::NotesWrite)),
        Some(Permission::SystemRead) => Ok(quote!(::assistant_wasm_sdk::Permission::SystemRead)),
        None => Err(Error::new(
            proc_macro2::Span::call_site(),
            format!("unknown permission `{value}`"),
        )),
    }
}

fn expr_string_array(expr: &Expr) -> syn::Result<Vec<String>> {
    let Expr::Array(ExprArray { elems, .. }) = expr else {
        return Err(Error::new_spanned(
            expr,
            "expected an array of string literals",
        ));
    };
    elems.iter().map(expr_string).collect()
}

fn parse_plugin_attrs(tokens: proc_macro2::TokenStream) -> syn::Result<PluginAttrs> {
    let mut parsed = PluginAttrs::default();
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("id") {
            parsed.id = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("name") {
            parsed.name = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("version") {
            parsed.version = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("description") {
            parsed.description = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("license") {
            parsed.license = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("entry") {
            parsed.entry = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("contract") {
            parsed.contract = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("architectures") {
            parsed.architectures = Some(expr_string_array(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("permissions") {
            parsed.permissions = Some(expr_string_array(&meta.value()?.parse()?)?);
        } else {
            return Err(meta.error("unknown assistant_plugin attribute"));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, tokens)?;
    Ok(parsed)
}

fn parse_tool_attrs(attr: &Attribute) -> syn::Result<ToolAttrs> {
    let mut parsed = ToolAttrs::default();
    attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("name") {
            parsed.name = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("description") {
            parsed.description = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("risk") {
            parsed.risk = Some(expr_string(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("permissions") {
            parsed.permissions = Some(expr_string_array(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("read_only") {
            parsed.read_only = Some(expr_bool(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("destructive") {
            parsed.destructive = Some(expr_bool(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("idempotent") {
            parsed.idempotent = Some(expr_bool(&meta.value()?.parse()?)?);
        } else if meta.path.is_ident("open_world") {
            parsed.open_world = Some(expr_bool(&meta.value()?.parse()?)?);
        } else {
            return Err(meta.error("unknown tool attribute"));
        }
        Ok(())
    })?;
    Ok(parsed)
}

fn doc_description(attrs: &[Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attr in attrs {
        if !attr.path().is_ident("doc") {
            continue;
        }
        let Meta::NameValue(name_value) = &attr.meta else {
            continue;
        };
        if let Expr::Lit(ExprLit {
            lit: Lit::Str(value),
            ..
        }) = &name_value.value
        {
            lines.push(value.value().trim().to_string());
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

fn take_tool_attr(attrs: &mut Vec<Attribute>) -> syn::Result<Option<ToolAttrs>> {
    let Some(position) = attrs.iter().position(|attr| attr.path().is_ident("tool")) else {
        return Ok(None);
    };
    let attr = attrs.remove(position);
    parse_tool_attrs(&attr).map(Some)
}

fn risk_info(risk: &str) -> syn::Result<(proc_macro2::TokenStream, bool, bool, bool)> {
    match risk {
        "read" => Ok((
            quote!(::assistant_wasm_sdk::RiskClass::Read),
            true,
            false,
            true,
        )),
        "write" => Ok((
            quote!(::assistant_wasm_sdk::RiskClass::Write),
            false,
            false,
            false,
        )),
        "dangerous" => Ok((
            quote!(::assistant_wasm_sdk::RiskClass::Dangerous),
            false,
            true,
            false,
        )),
        other => Err(Error::new(
            proc_macro2::Span::call_site(),
            format!("unknown risk `{other}` (expected read, write or dangerous)"),
        )),
    }
}

fn build_plugin(
    attr_tokens: proc_macro2::TokenStream,
    mut module: ItemMod,
) -> syn::Result<proc_macro2::TokenStream> {
    let plugin = parse_plugin_attrs(attr_tokens)?;
    let Some(id) = plugin.id.clone() else {
        return Err(Error::new(
            proc_macro2::Span::call_site(),
            "assistant_plugin requires `id`",
        ));
    };
    let Some(name) = plugin.name.clone() else {
        return Err(Error::new(
            proc_macro2::Span::call_site(),
            "assistant_plugin requires `name`",
        ));
    };
    let Some((_, items)) = module.content.as_mut() else {
        return Err(Error::new_spanned(
            &module,
            "assistant_plugin must be applied to an inline module",
        ));
    };

    let version = plugin
        .version
        .clone()
        .unwrap_or_else(|| "0.1.0".to_string());
    let description = plugin.description.clone().unwrap_or_default();
    let license = plugin.license.clone().unwrap_or_else(|| "MIT".to_string());
    let entry = plugin.entry.clone().unwrap_or_else(|| format!("{id}.wasm"));
    let contract = plugin.contract.clone();
    let architectures = plugin
        .architectures
        .clone()
        .unwrap_or_else(|| vec!["wasm32".to_string()]);
    let permissions = plugin.permissions.clone().unwrap_or_default();
    let permission_tokens: Vec<_> = permissions
        .iter()
        .map(|p| permission_path(p))
        .collect::<syn::Result<_>>()?;
    let permissions_expr = if permission_tokens.is_empty() {
        quote!(::std::iter::empty::<::assistant_wasm_sdk::Permission>())
    } else {
        quote!([#(#permission_tokens),*])
    };
    let arch_lits: Vec<_> = architectures.iter().map(|a| quote!(#a)).collect();

    let mut tool_metadata_tokens = Vec::new();
    let mut dispatch_arms = Vec::new();
    let mut seen_tool_names = std::collections::HashSet::new();

    for item in items.iter_mut() {
        let Item::Fn(function) = item else {
            continue;
        };
        let Some(tool) = take_tool_attr(&mut function.attrs)? else {
            continue;
        };
        validate_handler(function)?;

        let fn_ident = function.sig.ident.clone();
        let tool_name = tool
            .name
            .clone()
            .unwrap_or_else(|| format!("{id}_{}", fn_ident));
        let prefix = format!("{id}_");
        let Some(verb) = tool_name.strip_prefix(&prefix) else {
            return Err(Error::new_spanned(
                &*function,
                format!("tool name `{tool_name}` must start with `{prefix}`"),
            ));
        };
        if assistant_contract::Verb::parse(verb).is_none() {
            return Err(Error::new_spanned(
                &*function,
                format!("tool verb `{verb}` is not in the contract vocabulary"),
            ));
        }
        if !seen_tool_names.insert(tool_name.clone()) {
            return Err(Error::new_spanned(
                &*function,
                format!("duplicate tool name `{tool_name}`"),
            ));
        }
        let description = tool
            .description
            .clone()
            .or_else(|| doc_description(&function.attrs))
            .ok_or_else(|| {
                Error::new_spanned(&*function, "tool requires description or doc comment")
            })?;
        let risk = tool.risk.clone().ok_or_else(|| {
            Error::new_spanned(
                &*function,
                "tool requires risk = \"read\"|\"write\"|\"dangerous\"",
            )
        })?;
        let (risk_tokens, default_read_only, default_destructive, default_idempotent) =
            risk_info(&risk)?;
        let read_only = tool.read_only.unwrap_or(default_read_only);
        let destructive = tool.destructive.unwrap_or(default_destructive);
        let idempotent = tool.idempotent.unwrap_or(default_idempotent);
        let open_world = tool.open_world.unwrap_or(false);
        let tool_permissions = tool.permissions.unwrap_or_default();
        let tool_permission_tokens: Vec<_> = tool_permissions
            .iter()
            .map(|p| permission_path(p))
            .collect::<syn::Result<_>>()?;

        let arg_type = handler_arg_type(function)?;
        tool_metadata_tokens.push(quote! {
            ::assistant_wasm_sdk::tool_metadata(
                #tool_name,
                #description,
                ::assistant_wasm_sdk::strict_schema::<#arg_type>(),
                #risk_tokens,
                &[#(#tool_permission_tokens),*],
                #read_only,
                #destructive,
                #idempotent,
                #open_world,
            )
        });
        dispatch_arms.push(quote! {
            #tool_name => ::assistant_wasm_sdk::parse_tool_args::<#arg_type>(#tool_name, arguments)
                .map_or_else(::assistant_wasm_sdk::ToolResult::failure, #fn_ident),
        });
    }

    if tool_metadata_tokens.is_empty() {
        return Err(Error::new_spanned(
            &module,
            "assistant_plugin module must contain at least one #[tool] function",
        ));
    }

    let help_name = format!("{id}_help");
    let help_description = format!(
        "Show usage docs (arguments, examples, errors) for {name} tools. Call when unsure how to call a tool; optional `tool` filter."
    );
    let mut available_names: Vec<String> = seen_tool_names.iter().cloned().collect();
    available_names.push(help_name.clone());
    available_names.sort();
    let available = available_names.join(", ");
    let unknown_message = format!(
        "unknown {id} tool `{{tool}}`. Available {id} tools: {available}. Hint: use one of the listed tools or call `{help_name}` for usage; do not invent tool names."
    );

    let contract_override = contract.map(|contract| {
        quote! { manifest.contract = #contract.to_string(); }
    });

    let generated = quote! {
        /// Generated package metadata for this plugin.
        pub fn metadata() -> ::assistant_wasm_sdk::PackageMetadata {
            let mut manifest = ::assistant_wasm_sdk::Manifest::new(
                #id,
                #name,
                ::assistant_wasm_sdk::Runtime::Wasm,
                [#(#arch_lits),*],
                #permissions_expr,
            );
            manifest.version = #version.to_string();
            manifest.description = #description.to_string();
            manifest.license = Some(#license.to_string());
            manifest.entry = Some(#entry.to_string());
            #contract_override
            let mut tools = vec![#(#tool_metadata_tokens),*];
            tools.push(::assistant_wasm_sdk::tool_metadata(
                #help_name,
                #help_description,
                ::assistant_wasm_sdk::strict_schema::<::assistant_wasm_sdk::HelpArgs>(),
                ::assistant_wasm_sdk::RiskClass::Read,
                &[],
                true,
                false,
                true,
                false,
            ));
            ::assistant_wasm_sdk::PackageMetadata::new(manifest, tools)
        }

        /// Generated tool dispatcher used by the WASM ABI export.
        pub fn dispatch_plugin_tool(
            tool: &str,
            arguments: ::assistant_wasm_sdk::Value,
        ) -> ::assistant_wasm_sdk::ToolResult {
            match tool {
                #(#dispatch_arms)*
                #help_name => ::assistant_wasm_sdk::help_response(&metadata(), arguments),
                _ => ::assistant_wasm_sdk::ToolResult::failure(
                    ::assistant_wasm_sdk::ToolError::new(
                        ::assistant_wasm_sdk::ErrorCode::NotFound,
                        format!(#unknown_message),
                    ).retryable(false),
                ),
            }
        }

        assistant_wasm_sdk::export_plugin!(dispatch_plugin_tool);
    };
    let generated_file: syn::File = syn::parse2(generated)?;
    items.extend(generated_file.items);

    Ok(quote! { #module })
}

fn validate_handler(function: &ItemFn) -> syn::Result<()> {
    if function.sig.asyncness.is_some() {
        return Err(Error::new_spanned(
            function,
            "async tool handlers are not supported",
        ));
    }
    if function.sig.constness.is_some() {
        return Err(Error::new_spanned(
            function,
            "const tool handlers are not supported",
        ));
    }
    if !function.sig.generics.params.is_empty() {
        return Err(Error::new_spanned(
            function,
            "generic tool handlers are not supported",
        ));
    }
    let inputs: Punctuated<FnArg, Token![,]> = function.sig.inputs.iter().cloned().collect();
    if inputs.len() != 1 {
        return Err(Error::new_spanned(
            &function.sig,
            "tool handlers must take exactly one typed argument (e.g. `args: MyArgs`)",
        ));
    }
    match inputs.first().unwrap() {
        FnArg::Typed(_) => Ok(()),
        FnArg::Receiver(receiver) => Err(Error::new_spanned(
            receiver,
            "tool handlers cannot take self",
        )),
    }
}

fn handler_arg_type(function: &ItemFn) -> syn::Result<&syn::Type> {
    let Some(FnArg::Typed(arg)) = function.sig.inputs.first() else {
        return Err(Error::new_spanned(
            &function.sig,
            "tool handler must take one typed argument",
        ));
    };
    Ok(&arg.ty)
}

#[proc_macro_attribute]
pub fn assistant_plugin(attr: TokenStream, item: TokenStream) -> TokenStream {
    let attr_tokens = proc_macro2::TokenStream::from(attr);
    let module = parse_macro_input!(item as ItemMod);
    match build_plugin(attr_tokens, module) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.to_compile_error().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn parse_plugin_attr_tokens() {
        let parsed = parse_plugin_attrs(quote!(
            id = "example",
            name = "Example",
            version = "0.1.0",
            description = "desc",
            entry = "example.wasm",
            architectures = ["wasm32"],
            permissions = ["notes.read", "notes.write"]
        ))
        .unwrap();
        assert_eq!(parsed.id.as_deref(), Some("example"));
        assert_eq!(
            parsed.permissions.unwrap(),
            vec!["notes.read".to_string(), "notes.write".to_string()]
        );
    }

    #[test]
    fn parse_tool_attr_tokens() {
        let attr: Attribute = syn::parse_quote!(
            #[tool(risk = "read", permissions = ["notes.read"])]
        );
        let parsed = parse_tool_attrs(&attr).unwrap();
        assert_eq!(parsed.risk.as_deref(), Some("read"));
        assert_eq!(parsed.permissions.unwrap(), vec!["notes.read".to_string()]);
    }

    #[test]
    fn build_plugin_module() {
        let module: ItemMod = syn::parse_quote!(
            mod plugin {
                use super::*;

                /// Read a note by id.
                #[tool(risk = "read", permissions = ["notes.read"])]
                fn get(args: GetArgs) -> ToolResult {
                    host::call(Capability::NotesGet, json!({ "id": args.id }))
                }
            }
        );
        let result = build_plugin(
            quote!(
                id = "example",
                name = "Example WASM Plugin",
                description = "desc",
                entry = "example_plugin.wasm",
                architectures = ["wasm32"],
                permissions = ["notes.read"]
            ),
            module,
        );
        assert!(result.is_ok(), "{:?}", result.err());
    }
}
