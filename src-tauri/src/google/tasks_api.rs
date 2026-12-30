use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::google::calendar_api::{
    classify_http_status_with_retry_after, parse_json_body, retry_after_seconds, ApiError,
};
use crate::models::{Provenance, TaskListRecord, TaskRecord, TaskStatus};

pub const GOOGLE_TASKS_API_BASE: &str = "https://tasks.googleapis.com/tasks/v1";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleTaskListsResponse {
    #[serde(default)]
    items: Vec<GoogleTaskListDto>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleTaskListDto {
    id: String,
    title: Option<String>,
    etag: Option<String>,
    updated: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoogleTasksResponse {
    #[serde(default)]
    items: Vec<Value>,
    next_page_token: Option<String>,
}

#[derive(Clone)]
pub struct TasksApiClient {
    http: reqwest::Client,
    base_url: String,
}

impl TasksApiClient {
    pub fn new(http: reqwest::Client, base_url: impl Into<String>) -> Self {
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    pub async fn list_task_lists(
        &self,
        access_token: &str,
    ) -> Result<Vec<TaskListRecord>, ApiError> {
        let url = format!("{}/users/@me/lists", self.base_url);
        let resp = self
            .http
            .get(&url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }

        let parsed: GoogleTaskListsResponse =
            parse_json_body(&body)?;
        let now_iso = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

        Ok(parsed
            .items
            .into_iter()
            .enumerate()
            .map(|(idx, tl)| TaskListRecord {
                id: tl.id,
                title: tl.title.unwrap_or_else(|| "My Tasks".to_string()),
                is_default: idx == 0,
                provenance: Provenance::Google,
                updated_at: tl.updated.unwrap_or_else(|| now_iso.clone()),
                etag: tl.etag,
                deleted_at: None,
            })
            .collect())
    }

    pub async fn list_tasks(
        &self,
        access_token: &str,
        task_list_id: &str,
    ) -> Result<Vec<TaskRecord>, ApiError> {
        let mut all = Vec::new();
        let mut page_token: Option<String> = None;

        loop {
            let mut url = url::Url::parse(&format!(
                "{}/lists/{}/tasks",
                self.base_url,
                urlencoding_segment(task_list_id)
            ))
            .map_err(|e| ApiError::Parse(e.to_string()))?;
            {
                let mut qp = url.query_pairs_mut();
                qp.append_pair("showCompleted", "true");
                qp.append_pair("showHidden", "true");
                qp.append_pair("showDeleted", "true");
                qp.append_pair("maxResults", "100");
                if let Some(pt) = &page_token {
                    qp.append_pair("pageToken", pt);
                }
            }

            let resp = self
                .http
                .get(url)
                .bearer_auth(access_token)
                .send()
                .await
                .map_err(|e| ApiError::Network(e.to_string()))?;
            let status = resp.status();
            let retry_after = retry_after_seconds(resp.headers());
            let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
            if !status.is_success() {
                return Err(classify_http_status_with_retry_after(status, body, retry_after));
            }
            let parsed: GoogleTasksResponse =
                parse_json_body(&body)?;
            for item in parsed.items {
                if let Some(t) = parse_google_task_json(&item, task_list_id) {
                    all.push(t);
                }
            }
            match parsed.next_page_token {
                Some(pt) if !pt.is_empty() => page_token = Some(pt),
                _ => break,
            }
        }
        Ok(all)
    }

    pub async fn create_task(
        &self,
        access_token: &str,
        task_list_id: &str,
        task: &TaskRecord,
    ) -> Result<TaskRecord, ApiError> {
        let url = format!(
            "{}/lists/{}/tasks",
            self.base_url,
            urlencoding_segment(task_list_id)
        );
        let resp = self
            .http
            .post(&url)
            .bearer_auth(access_token)
            .json(&task_to_google_json(task))
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let val: Value = parse_json_body(&body)?;
        parse_google_task_json(&val, task_list_id)
            .ok_or_else(|| ApiError::Parse("Missing id in created Google task".to_string()))
    }

    pub async fn patch_task(
        &self,
        access_token: &str,
        task_list_id: &str,
        task_id: &str,
        task: &TaskRecord,
    ) -> Result<TaskRecord, ApiError> {
        let url = format!(
            "{}/lists/{}/tasks/{}",
            self.base_url,
            urlencoding_segment(task_list_id),
            urlencoding_segment(task_id)
        );
        let resp = self
            .http
            .patch(&url)
            .bearer_auth(access_token)
            .json(&task_to_google_json(task))
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(classify_http_status_with_retry_after(status, body, retry_after));
        }
        let val: Value = parse_json_body(&body)?;
        parse_google_task_json(&val, task_list_id)
            .ok_or_else(|| ApiError::Parse("Missing id in patched Google task".to_string()))
    }

    pub async fn delete_task(
        &self,
        access_token: &str,
        task_list_id: &str,
        task_id: &str,
    ) -> Result<(), ApiError> {
        let url = format!(
            "{}/lists/{}/tasks/{}",
            self.base_url,
            urlencoding_segment(task_list_id),
            urlencoding_segment(task_id)
        );
        let resp = self
            .http
            .delete(&url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        let retry_after = retry_after_seconds(resp.headers());
        if status.is_success() || matches!(status.as_u16(), 404 | 410) {
            return Ok(());
        }
        let body = resp.text().await.map_err(|e| ApiError::Network(e.to_string()))?;
        Err(classify_http_status_with_retry_after(status, body, retry_after))
    }
}

fn urlencoding_segment(seg: &str) -> String {
    url::form_urlencoded::byte_serialize(seg.as_bytes()).collect()
}

pub fn task_to_google_json(task: &TaskRecord) -> Value {
    let mut obj = json!({
        "title": task.title,
        "notes": task.notes,
        "status": task.status.as_str(),
    });
    if let Some(due) = &task.due_date {
        obj["due"] = json!(format!("{}T00:00:00.000Z", due.get(..10).unwrap_or(due)));
    } else {
        obj["due"] = Value::Null;
    }
    if task.status == TaskStatus::Completed {
        if let Some(c) = &task.completed_at {
            obj["completed"] = json!(c);
        }
    } else {
        obj["completed"] = Value::Null;
    }
    obj
}

pub fn parse_google_task_json(val: &Value, task_list_id: &str) -> Option<TaskRecord> {
    let id = val.get("id")?.as_str()?.to_string();
    let status_str = val.get("status").and_then(|v| v.as_str()).unwrap_or("needsAction");
    let deleted = val.get("deleted").and_then(|v| v.as_bool()).unwrap_or(false);
    let updated_at = val
        .get("updated")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string());
    let due_date = val
        .get("due")
        .and_then(|v| v.as_str())
        .and_then(|s| s.get(..10))
        .map(str::to_string);

    Some(TaskRecord {
        id,
        task_list_id: task_list_id.to_string(),
        title: val.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        notes: val.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        due_date,
        status: TaskStatus::from_db(status_str),
        completed_at: val.get("completed").and_then(|v| v.as_str()).map(str::to_string),
        position: val.get("position").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        parent_task_id: val.get("parent").and_then(|v| v.as_str()).map(str::to_string),
        provenance: Provenance::Google,
        updated_at: updated_at.clone(),
        etag: val.get("etag").and_then(|v| v.as_str()).map(str::to_string),
        deleted_at: if deleted { Some(updated_at) } else { None },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urlencoding_segment_encodes_special_task_list_ids() {
        assert_eq!(urlencoding_segment("tl#1@group"), "tl%231%40group");
        assert_eq!(urlencoding_segment("default"), "default");
    }
}
