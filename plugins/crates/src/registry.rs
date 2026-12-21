use super::*;
use openidea_plugin::HttpRequest;
use semver::Version;

fn api(path: &str) -> Outcome<Value> {
    let mut req = HttpRequest::get(&format!("https://crates.io/api/v1/crates{path}")).header(
        "User-Agent",
        "OpenIDEA-Crate-Manager/0.1 (https://github.com/santoro-mariano/openidea-plugins)",
    );
    req.timeout_ms = Some(12000);
    let res = host::fetch(&req).map_err(explain)?;
    if res.status != 200 {
        return Err(format!("crates.io returned HTTP {}", res.status));
    }
    serde_json::from_slice(&res.body).map_err(|e| e.to_string())
}
fn list<'a>(data: &'a Value, key: &str) -> Outcome<&'a Vec<Value>> {
    data[key]
        .as_array()
        .ok_or_else(|| format!("Missing {key} from crates.io"))
}
#[derive(serde::Deserialize)]
pub struct Search {
    query: String,
    cursor: Option<String>,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    categories: Vec<String>,
}

pub fn search(search: Search) -> Outcome<Value> {
    let policy = Cooldown::read()?;
    let Search {
        query,
        cursor,
        keywords,
        categories,
    } = search;
    if categories.len() > 5 || keywords.len() > 5 {
        return Err("Use up to five categories and five keywords.".into());
    }
    let mut params = form_urlencoded::Serializer::new(String::from("?per_page=25"));
    if !query.is_empty() {
        params.append_pair("q", &query);
    } else if categories.is_empty() && keywords.is_empty() {
        params.append_pair("sort", "recent-downloads");
    }
    match keywords.as_slice() {
        [] => (),
        [keyword] => {
            params.append_pair("keyword", keyword);
        }
        _ => {
            params.append_pair("all_keywords", &keywords.join(" "));
        }
    }
    let mut categories = categories.iter();
    if let Some(first) = categories.next() {
        params.append_pair("category", first);
    }
    if let Some(cursor) = &cursor {
        params.append_pair("seek", cursor);
    }
    let data = api(&params.finish())?;
    let next_cursor = data["meta"]["next_page"]
        .as_str()
        .and_then(|page| page.strip_prefix('?'))
        .and_then(|params| {
            form_urlencoded::parse(params.as_bytes())
                .find(|(name, _)| name == "seek")
                .map(|(_, value)| value.into_owned())
        })
        .filter(|value| !value.is_empty() && Some(value) != cursor.as_ref());
    let mut candidates = list(&data, "crates")?
        .iter()
        .filter(|c| c["yanked"] != true && c["num_versions"] != 0)
        .filter_map(|c| {
            let version = [&c["max_stable_version"], &c["max_version"]]
                .into_iter()
                .filter_map(Value::as_str)
                .find(|v| Version::parse(v).is_ok())?;
            Some((c, version))
        })
        .collect::<Vec<_>>();
    for category in categories {
        if candidates.is_empty() {
            break;
        }
        let mut params = form_urlencoded::Serializer::new(String::from("?per_page=25"));
        params.append_pair("category", category);
        for (c, _) in &candidates {
            params.append_pair("ids[]", c["id"].as_str().ok_or("Missing crate name")?);
        }
        let page = api(&params.finish())?;
        let matches = list(&page, "crates")?
            .iter()
            .filter_map(|c| c["id"].as_str())
            .collect::<BTreeSet<_>>();
        candidates.retain(|(c, _)| c["id"].as_str().is_some_and(|id| matches.contains(id)));
    }
    let results = candidates
        .into_iter()
        .map(|(c, version)| {
            let mut row =
                json!({"name": c["id"], "description": c["description"], "version": version});
            if policy.as_ref().is_some_and(|p| !p.allows(&c["updated_at"])) {
                row["checkDate"] = json!(true);
            }
            row
        })
        .collect::<Vec<_>>();
    Ok(json!({"results":results,"nextCursor":next_cursor}))
}
fn publisher(account: &Value) -> Option<String> {
    let name = account["name"].as_str().and_then(display_name);
    let login = account["login"].as_str().and_then(display_name);
    match (name, login) {
        (Some(n), Some(l)) if !n.eq_ignore_ascii_case(l) => Some(format!("{n} (@{l})")),
        (_, Some(l)) => Some(format!("@{l}")),
        (Some(n), None) => Some(n.to_owned()),
        _ => None,
    }
}

pub fn details(name: &str, versions_only: bool) -> Outcome<Value> {
    let policy = Cooldown::read()?;
    let suffix = if versions_only { "/versions" } else { "" };
    let data = api(&format!("/{name}{suffix}"))?;
    let mut versions = vec![];
    for v in list(&data, "versions")?
        .iter()
        .filter(|v| v["yanked"] == false)
    {
        let features = v["features"].as_object().ok_or("Missing features")?;
        let mut version = json!({"version":v["num"],"license":v["license"],
            "publishedAt":v["created_at"],"downloads":v["downloads"],
            "features":features.keys().collect::<BTreeSet<_>>(),
            "defaults":features.get("default").unwrap_or(&json!([]))});
        if let Some(name) = publisher(&v["published_by"]) {
            version["publishedBy"] = json!(name);
        }
        if policy.as_ref().is_some_and(|p| !p.allows(&v["created_at"])) {
            version["excluded"] = json!(true);
        }
        versions.push(version);
    }
    if versions_only {
        return Ok(json!({"details":{"name":name,"versions":versions}}));
    }
    let c = &data["crate"];
    let docs = c["documentation"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("https://docs.rs/{name}"));
    Ok(
        json!({"details":{"name":name,"versions":versions,"description":c["description"],
        "homepage":c["homepage"],"repository":c["repository"],"docs":docs,
        "categories":c["categories"],"downloads":c["downloads"]}}),
    )
}
pub fn updates(info: &Workspace) -> Outcome<Value> {
    let policy = Cooldown::read()?;
    let names = info
        .candidates()
        .map(|d| &d.name)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let mut latest = BTreeMap::new();
    for batch in names.chunks(50) {
        let mut params = form_urlencoded::Serializer::new(String::from("?per_page=50"));
        for name in batch {
            params.append_pair("ids[]", name);
        }
        let data = api(&params.finish())?;
        for c in list(&data, "crates")? {
            if let (Some(name), Some(v)) = (c["id"].as_str(), c["max_stable_version"].as_str())
                && let Ok(version) = Version::parse(v)
                && version.pre.is_empty()
            {
                let check = policy.as_ref().is_some_and(|p| !p.allows(&c["updated_at"]));
                latest.insert(name.to_owned(), (version, check));
            }
        }
    }
    let mut updates = vec![];
    for d in info.candidates() {
        if let Some((v, check)) = latest.get(&d.name)
            && let Ok(current) = Version::parse(&d.version)
            && v.cmp_precedence(&current).is_gt()
        {
            let mut row = json!(d);
            row["latest"] = json!(v.to_string());
            if *check {
                row["checkDate"] = json!(true);
            }
            updates.push(row);
        }
    }
    Ok(json!({"updates":updates}))
}

pub fn eligible(name: &str, current: &Value) -> Outcome<Value> {
    let policy = Cooldown::read()?;
    let installed = current
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let mut dates = BTreeMap::new();
    let data = api(&format!("/{name}/versions"))?;
    let mut stable = None;
    let mut prerelease = None;
    for release in list(&data, "versions")? {
        if let Some(num) = release["num"].as_str()
            && installed.contains(num)
            && let Some(date) = release["created_at"].as_str()
            && chrono::DateTime::parse_from_rfc3339(date).is_ok()
        {
            dates.insert(num, date);
        }
        if release["yanked"] != false
            || policy
                .as_ref()
                .is_none_or(|p| !p.allows(&release["created_at"]))
        {
            continue;
        }
        let Some(v) = release["num"].as_str().and_then(|v| Version::parse(v).ok()) else {
            continue;
        };
        let best = if v.pre.is_empty() {
            &mut stable
        } else {
            &mut prerelease
        };
        if best
            .as_ref()
            .is_none_or(|old| v.cmp_precedence(old).is_gt())
        {
            *best = Some(v);
        }
    }
    let newer = installed
        .into_iter()
        .filter(|v| {
            stable
                .as_ref()
                .is_some_and(|s| Version::parse(v).is_ok_and(|old| s.cmp_precedence(&old).is_gt()))
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"eligible":{"name":name,"dates":dates,"version":stable.as_ref().or(prerelease.as_ref()).map(ToString::to_string),
        "stable":stable.as_ref().map(ToString::to_string),"newerThan":newer}}),
    )
}
