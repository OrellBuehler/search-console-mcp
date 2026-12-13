use super::shared::site_arg;
use crate::prelude::*;

fn feedpath_arg() -> S {
    string().describe("Full sitemap URL, e.g. 'https://example.com/sitemap.xml'")
}

fn sitemap_path(site: &str, feedpath: &str) -> String {
    format!("/sites/{}/sitemaps/{}", enc(site), enc(feedpath))
}

pub fn register(r: &mut Registry, allow_destructive: bool) {
    r.tool(
        "list_sitemaps",
        "List sitemaps submitted for a property. Each sitemap has path, lastSubmitted, lastDownloaded, isPending, isSitemapsIndex, type, warnings and errors counts, and contents[] with per-type submitted/indexed URL counts. Pass sitemap_index to list the child sitemaps of a sitemap index file instead. Use submit_sitemap to add one and get_sitemap for a single sitemap's details.",
        object(vec![
            ("site_url", site_arg()),
            (
                "sitemap_index",
                string().optional().describe("URL of a sitemap index file, e.g. 'https://example.com/sitemap_index.xml'; lists the sitemaps it contains"),
            ),
        ]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            let res = ctx
                .client
                .get(
                    &format!("/sites/{}/sitemaps", enc(&site)),
                    &[("sitemapIndex", a.str("sitemap_index"))],
                )
                .await?;
            let mut out = Map::new();
            out.insert("siteUrl".into(), json!(site));
            out.extend(counted(&res, "sitemap")?);
            Ok(Value::Object(out))
        },
    );

    r.tool(
        "get_sitemap",
        "Get one submitted sitemap's details: lastSubmitted, lastDownloaded, isPending (submitted but not yet processed), isSitemapsIndex, type, warnings and errors counts, and contents[] with submitted/indexed URL counts per content type. Get sitemap URLs from list_sitemaps.",
        object(vec![("site_url", site_arg()), ("feedpath", feedpath_arg())]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            ctx.client.get(&sitemap_path(&site, a.req("feedpath")), &[]).await
        },
    );

    r.tool(
        "submit_sitemap",
        "Submit a sitemap (or resubmit an existing one to request reprocessing). The sitemap must be accessible at the given URL within the property. Processing is asynchronous — check status with get_sitemap (isPending, errors, warnings). Requires the service account to have Full permission on the property.",
        object(vec![("site_url", site_arg()), ("feedpath", feedpath_arg())]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            let feedpath = a.req("feedpath");
            ctx.client.put(&sitemap_path(&site, feedpath), None).await?;
            Ok(json!({"siteUrl": site, "feedpath": feedpath, "submitted": true}))
        },
    );

    if !allow_destructive {
        return;
    }

    r.tool(
        "delete_sitemap",
        "Delete a sitemap from Search Console. This removes the submission record; it does not delete the sitemap file from the website or immediately deindex its URLs. Requires GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE and Full permission on the property.",
        object(vec![("site_url", site_arg()), ("feedpath", feedpath_arg())]),
        |ctx, a| async move {
            let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?;
            let feedpath = a.req("feedpath");
            ctx.client.del(&sitemap_path(&site, feedpath)).await?;
            Ok(json!({"siteUrl": site, "feedpath": feedpath, "deleted": true}))
        },
    );
}
