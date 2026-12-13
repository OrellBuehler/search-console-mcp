use super::shared::site_arg;
use crate::prelude::*;

pub fn register(r: &mut Registry, allow_destructive: bool) {
    r.tool(
        "list_sites",
        "List all Search Console properties the service account has access to. Each entry has siteUrl (either a URL-prefix property like 'https://example.com/' or a domain property like 'sc-domain:example.com') and permissionLevel (siteOwner, siteFullUser, siteRestrictedUser, or siteUnverifiedUser). Use the returned siteUrl values as site_url in the other tools. If a property is missing, its owner must add the service account's email under Settings > Users and permissions in Search Console.",
        object(vec![]),
        |ctx, _| async move {
            let res = ctx.client.get("/sites", &[]).await?;
            Ok(Value::Object(counted(&res, "siteEntry")?))
        },
    );

    r.tool(
        "get_site",
        "Get one Search Console property's info: siteUrl and the service account's permissionLevel (siteOwner, siteFullUser, siteRestrictedUser, or siteUnverifiedUser). Returns 404 if the service account has no access to the property.",
        object(vec![("site_url", site_arg())]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            ctx.client.get(&format!("/sites/{}", enc(&site)), &[]).await
        },
    );

    r.tool(
        "add_site",
        "Add a property to the service account's Search Console account. The site must already be verified (by an owner adding the service account, or via prior verification) — this call does not verify ownership; an unverified site shows up with permissionLevel siteUnverifiedUser and its data is inaccessible. Returns no body on success; verify with get_site or list_sites.",
        object(vec![(
            "site_url",
            string().describe("Property to add: 'https://example.com/' (URL-prefix) or 'sc-domain:example.com' (domain)"),
        )]),
        |ctx, a| async move {
            let site = a.req("site_url");
            ctx.client.put(&format!("/sites/{}", enc(site)), None).await?;
            Ok(json!({"siteUrl": site, "added": true}))
        },
    );

    if !allow_destructive {
        return;
    }

    r.tool(
        "delete_site",
        "Remove a property from the service account's Search Console account. This only removes the account's access to the property; it does not delete any data in Google or affect other users of the property. Requires GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE.",
        object(vec![(
            "site_url",
            string().describe("Property to remove: 'https://example.com/' or 'sc-domain:example.com' (no default — must be explicit)"),
        )]),
        |ctx, a| async move {
            let site = a.req("site_url");
            ctx.client.del(&format!("/sites/{}", enc(site))).await?;
            Ok(json!({"siteUrl": site, "deleted": true}))
        },
    );
}
