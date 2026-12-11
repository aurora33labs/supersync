//! Per-project workflows: statuses, filters, bulk moves, permissions and the MCP tools.
mod common;
use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

fn social() -> Value {
    json!({"statuses": [
        {"name":"Nuevo","color":"gray","category":"todo"},
        {"name":"Aprobado","color":"blue","category":"active"},
        {"name":"Programado","color":"violet","category":"active"},
        {"name":"Publicado","color":"green","category":"done"},
        {"name":"Descartado","color":"red","category":"closed"}
    ]})
}
async fn publish(s: &Server, token: &str, project: &str, title: &str) -> String {
    s.ok(
        "POST",
        &format!("/projects/{project}/items"),
        token,
        note(title),
    )
    .await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
fn titles(page: &Value) -> Vec<String> {
    let mut t: Vec<String> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_string())
        .collect();
    t.sort();
    t
}
async fn mcp(s: &Server, token: &str, name: &str, args: Value) -> (bool, Value) {
    let body: Value = s
        .http
        .post(format!("{}/mcp", s.url))
        .bearer_auth(token)
        .header("accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let result = &body["result"];
    let text = result["content"][0]["text"].as_str().unwrap_or_default();
    (
        result["isError"].as_bool().unwrap_or(false),
        serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.into())),
    )
}

#[tokio::test]
async fn workflow_statuses_filters_and_permissions() {
    let s = server().await;
    let olga = s.account("olga").await;
    let rita = s.account("rita").await;
    let ed = s.account("eddie").await;
    // A project always has a workflow: the basic one by default, a template, or its own list.
    let plain = s
        .ok("POST", "/projects", &olga, json!({"name":"Plain"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let wf = s
        .ok(
            "GET",
            &format!("/projects/{plain}/workflow"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(wf["statuses"][0]["name"], "Draft");
    assert_eq!(wf["statuses"][3]["category"], "done");
    assert_eq!(wf["automatic"], false);
    let es = s
        .ok(
            "POST",
            "/projects",
            &olga,
            json!({"name":"Redes","workflow":{"template":"social","locale":"es"}}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        s.ok(
            "GET",
            &format!("/projects/{es}/workflow"),
            &olga,
            Value::Null
        )
        .await["statuses"][3]["name"],
        "Programado"
    );
    let (status, _) = s
        .call(
            "POST",
            "/projects",
            &olga,
            json!({"name":"Bad","workflow":{"statuses":[{"name":"Solo","color":"gray","category":"todo"}]}}),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "one status is not a workflow"
    );
    let templates = s
        .ok("GET", "/workflow/templates?locale=es", &olga, Value::Null)
        .await;
    assert_eq!(templates["templates"][0]["key"], "basic");
    assert_eq!(templates["templates"][0]["statuses"][0]["name"], "Borrador");

    let p = s
        .ok(
            "POST",
            "/projects",
            &olga,
            json!({"name":"Social","workflow":social()}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.join(&olga, &p, &rita, "reader").await;
    s.join(&olga, &p, &ed, "editor").await;

    // Publications start in the first status.
    let old = publish(&s, &olga, &p, "Old post").await;
    assert_eq!(
        s.ok("GET", &format!("/items/{old}"), &olga, Value::Null)
            .await["status"]["name"],
        "Nuevo"
    );

    // Only owners change it; it can't be turned off.
    let (status, _) = s
        .call("PUT", &format!("/projects/{p}/workflow"), &ed, social())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = s
        .call("PUT", &format!("/projects/{p}/workflow"), &olga, json!({"statuses":[{"name":"A","color":"gray","category":"todo"},{"name":"á","color":"gray","category":"done"}]}))
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "names differing only in accents clash"
    );
    let (status, err) = s
        .call(
            "PUT",
            &format!("/projects/{p}/workflow"),
            &olga,
            json!({"statuses":[]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["code"], "workflow_required");

    // New publications start in the first status too.
    let a = publish(&s, &ed, &p, "Reel A").await;
    let b = publish(&s, &ed, &p, "Reel B").await;
    let c = publish(&s, &ed, &p, "Reel C").await;
    assert_eq!(
        s.ok("GET", &format!("/items/{a}"), &ed, Value::Null).await["status"]["category"],
        "todo"
    );

    // Editors move one (by name, ignoring case and accents); it is not a new version.
    let moved = s
        .ok(
            "PUT",
            &format!("/items/{a}/status"),
            &ed,
            json!({"status":"aprobádo"}),
        )
        .await;
    assert_eq!(moved["changed"], true);
    let item = s.ok("GET", &format!("/items/{a}"), &ed, Value::Null).await;
    assert_eq!(item["status"]["name"], "Aprobado");
    assert_eq!(item["status"]["by"], "eddie");
    assert_eq!(item["version"], 1);
    let again = s
        .ok(
            "PUT",
            &format!("/items/{a}/status"),
            &ed,
            json!({"status":"Aprobado"}),
        )
        .await;
    assert_eq!(again["changed"], false);
    let (status, err) = s
        .call(
            "PUT",
            &format!("/items/{a}/status"),
            &ed,
            json!({"status":"Listo"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        err["message"].as_str().unwrap().contains("Nuevo, Aprobado"),
        "{err}"
    );
    // Readers can't.
    let (status, _) = s
        .call(
            "PUT",
            &format!("/items/{a}/status"),
            &rita,
            json!({"status":"Publicado"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Bulk move.
    let r = s
        .ok(
            "POST",
            &format!("/projects/{p}/status"),
            &ed,
            json!({"items":[b,c],"status":"Publicado"}),
        )
        .await;
    assert_eq!(r["changed"], 2);
    s.ok(
        "PUT",
        &format!("/items/{c}/status"),
        &ed,
        json!({"status":"Descartado"}),
    )
    .await;

    // Filters: by stage (open = todo + active) and by status names.
    let open = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?stage=open"),
            &rita,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&open), ["Old post", "Reel A"]);
    let done = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?stage=done,closed"),
            &rita,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&done), ["Reel B", "Reel C"]);
    let named = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?status=aprobado,publicado"),
            &rita,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&named), ["Reel A", "Reel B"]);
    let both = s
        .ok(
            "GET",
            &format!("/projects/{p}/items?status=Nuevo,Aprobado&stage=todo"),
            &rita,
            Value::Null,
        )
        .await;
    assert_eq!(titles(&both), ["Old post"]);

    // The activity says who moved what, from where to where.
    let events = s
        .ok(
            "GET",
            &format!("/projects/{p}/events?order=desc"),
            &olga,
            Value::Null,
        )
        .await;
    let change = events["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "status_changed" && e["item_id"] == a)
        .unwrap();
    assert_eq!(
        change["detail"],
        json!({"from":"Nuevo","to":"Aprobado","category":"active"})
    );

    // Renaming keeps publications where they are; removing a status asks where they go.
    let mut list = s
        .ok(
            "GET",
            &format!("/projects/{p}/workflow"),
            &olga,
            Value::Null,
        )
        .await["statuses"]
        .as_array()
        .unwrap()
        .clone();
    list[1]["name"] = json!("Aprobado ✓");
    let descartado = list.remove(4);
    let (status, err) = s
        .call(
            "PUT",
            &format!("/projects/{p}/workflow"),
            &olga,
            json!({"statuses":list}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(err["code"], "reassign_required");
    let wf = s
        .ok(
            "PUT",
            &format!("/projects/{p}/workflow"),
            &olga,
            json!({"statuses":list,"reassign":{descartado["id"].as_str().unwrap():"Publicado"}}),
        )
        .await;
    assert_eq!(wf["statuses"].as_array().unwrap().len(), 4);
    assert_eq!(
        s.ok("GET", &format!("/items/{a}"), &ed, Value::Null).await["status"]["name"],
        "Aprobado ✓"
    );
    assert_eq!(
        s.ok("GET", &format!("/items/{c}"), &ed, Value::Null).await["status"]["name"],
        "Publicado"
    );

    // Moving keeps a status with the same name in the target project, else starts over.
    s.ok(
        "POST",
        &format!("/items/{b}/move"),
        &olga,
        json!({"project":plain}),
    )
    .await;
    assert_eq!(
        s.ok("GET", &format!("/items/{b}"), &olga, Value::Null)
            .await["status"]["name"],
        "Draft"
    );
    s.ok(
        "PUT",
        &format!("/items/{a}/status"),
        &olga,
        json!({"status":"Publicado"}),
    )
    .await;
    s.ok(
        "POST",
        &format!("/items/{a}/move"),
        &olga,
        json!({"project":es}),
    )
    .await;
    assert_eq!(
        s.ok("GET", &format!("/items/{a}"), &olga, Value::Null)
            .await["status"]["name"],
        "Publicado"
    );
    s.ok(
        "PUT",
        &format!("/items/{a}/status"),
        &olga,
        json!({"status":"Descartado"}),
    )
    .await;
    s.ok(
        "POST",
        &format!("/items/{a}/move"),
        &olga,
        json!({"project":p}),
    )
    .await;
    assert_eq!(
        s.ok("GET", &format!("/items/{a}"), &olga, Value::Null)
            .await["status"]["name"],
        "Nuevo",
        "Descartado was removed from this project"
    );
}

#[tokio::test]
async fn projects_from_before_get_the_default_workflow() {
    let s = server().await;
    let olga = s.account("olga").await;
    let p = s
        .ok("POST", "/projects", &olga, json!({"name":"Old"}))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item = publish(&s, &olga, &p, "Old asset").await;
    // As it was before workflows were required.
    sqlx::query("UPDATE items SET status_id=NULL WHERE project_id=?")
        .bind(&p)
        .execute(&s.state.db)
        .await
        .unwrap();
    sqlx::query("DELETE FROM statuses WHERE project_id=?")
        .bind(&p)
        .execute(&s.state.db)
        .await
        .unwrap();

    let filled = supersync_server::workflow::backfill(&s.state.db, "es")
        .await
        .unwrap();
    assert_eq!(filled, 1);
    let wf = s
        .ok(
            "GET",
            &format!("/projects/{p}/workflow"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(wf["automatic"], true);
    let names: Vec<&str> = wf["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["Borrador", "En revisión", "Aprobado", "Final", "Descartado"]
    );
    assert_eq!(
        s.ok("GET", &format!("/items/{item}"), &olga, Value::Null)
            .await["status"]["name"],
        "Borrador"
    );
    let events = s
        .ok(
            "GET",
            &format!("/projects/{p}/events?order=desc"),
            &olga,
            Value::Null,
        )
        .await;
    assert_eq!(events["items"][0]["action"], "workflow_changed");
    assert_eq!(events["items"][0]["via"], "SuperSync");
    // Running it again changes nothing; the owner keeps it and the note goes away.
    assert_eq!(
        supersync_server::workflow::backfill(&s.state.db, "es")
            .await
            .unwrap(),
        0
    );
    s.ok(
        "POST",
        &format!("/projects/{p}/workflow/ack"),
        &olga,
        Value::Null,
    )
    .await;
    assert_eq!(
        s.ok(
            "GET",
            &format!("/projects/{p}/workflow"),
            &olga,
            Value::Null
        )
        .await["automatic"],
        false
    );
}

#[tokio::test]
async fn agents_list_pending_and_mark_published() {
    let s = server().await;
    let olga = s.account("olga").await;
    let p = s
        .ok(
            "POST",
            "/projects",
            &olga,
            json!({"name":"Social","workflow":social()}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let a = publish(&s, &olga, &p, "Carousel").await;
    let b = publish(&s, &olga, &p, "Story").await;
    s.ok(
        "PUT",
        &format!("/items/{a}/status"),
        &olga,
        json!({"status":"Aprobado"}),
    )
    .await;

    let read = s.token(&olga, Some(&p), "read").await;
    let agent = s.token(&olga, Some(&p), "write").await;
    let (_, projects) = mcp(&s, &read, "list_projects", json!({})).await;
    assert_eq!(
        projects[0]["workflow"][1],
        json!({"name":"Aprobado","category":"active","count":1})
    );

    let (err, page) = mcp(
        &s,
        &read,
        "search_items",
        json!({"project_id":p,"status":"aprobado"}),
    )
    .await;
    assert!(!err, "{page}");
    assert_eq!(titles(&page), ["Carousel"]);
    let (_, page) = mcp(
        &s,
        &read,
        "search_items",
        json!({"project_id":p,"stage":"open"}),
    )
    .await;
    assert_eq!(titles(&page), ["Carousel", "Story"]);

    // A read-only token can't move anything.
    let (_, out) = mcp(
        &s,
        &read,
        "set_status",
        json!({"item_ids":[a],"status":"Programado"}),
    )
    .await;
    assert!(out[0]["error"].is_string(), "{out}");

    let (err, out) = mcp(
        &s,
        &agent,
        "set_status",
        json!({"item_ids":[a,"missing"],"status":"programado","comment":"Scheduled in Buffer: https://buffer.example/p/1"}),
    )
    .await;
    assert!(!err, "{out}");
    assert_eq!(out[0]["status"], "Programado");
    assert_eq!(out[0]["comment"], "added");
    assert!(out[1]["error"].is_string());
    let comments = s
        .ok("GET", &format!("/items/{a}/comments"), &olga, Value::Null)
        .await;
    assert!(comments.to_string().contains("buffer.example"));
    // The activity names the agent.
    let events = s
        .ok(
            "GET",
            &format!("/projects/{p}/events?order=desc"),
            &olga,
            Value::Null,
        )
        .await;
    let change = events["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| {
            e["action"] == "status_changed"
                && e["item_id"] == a
                && e["detail"]["to"] == "Programado"
        })
        .unwrap();
    assert_eq!(change["via"], "agent");
    let _ = b;
}

#[tokio::test]
async fn status_counts_skip_the_trash_and_other_projects() {
    let s = server().await;
    let olga = s.account("olga").await;
    let new = |name: &'static str| {
        let (s, olga) = (&s, &olga);
        async move {
            s.ok("POST", "/projects", olga, json!({"name": name})).await["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let (p, q) = (new("Counted").await, new("Elsewhere").await);
    let a = publish(&s, &olga, &p, "A").await;
    publish(&s, &olga, &p, "B").await;
    let gone = publish(&s, &olga, &p, "C").await;
    publish(&s, &olga, &q, "D").await;
    s.ok(
        "PUT",
        &format!("/items/{a}/status"),
        &olga,
        json!({"status":"In review"}),
    )
    .await;
    s.ok("DELETE", &format!("/items/{gone}"), &olga, Value::Null)
        .await;
    let counts = |project: String| {
        let (s, olga) = (&s, &olga);
        async move {
            s.ok(
                "GET",
                &format!("/projects/{project}/workflow"),
                olga,
                Value::Null,
            )
            .await["statuses"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| {
                    (
                        x["name"].as_str().unwrap().to_string(),
                        x["count"].as_i64().unwrap(),
                    )
                })
                .filter(|(_, n)| *n > 0)
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        counts(p).await,
        vec![("Draft".to_string(), 1), ("In review".to_string(), 1)]
    );
    assert_eq!(counts(q).await, vec![("Draft".to_string(), 1)]);
}
