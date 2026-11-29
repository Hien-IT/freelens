/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The node terminal's pod (`specs/005-terminal-pty`, contracts/node-shell.md,
//! research R11), as `main/shell-session/node-shell-session/node-shell-session.ts`
//! creates it, waits for it and removes it.

use std::time::Duration;

use http::{Method, Request};
use http_body_util::BodyExt;
use serde_json::{Value, json};

use crate::cluster::Clusters;
use crate::cluster::client::{ClientError, ClusterClient};
use crate::messaging::Log;

/// The image of a Linux node's shell when the cluster sets none.
pub const LINUX_IMAGE: &str = "docker.io/library/alpine";
/// The image of a Windows node's shell when the cluster sets none.
pub const WINDOWS_IMAGE: &str = "mcr.microsoft.com/powershell";
/// How long the pod may take to run.
pub const WAIT_LIMIT: Duration = Duration::from_secs(2 * 60);
const PODS: &str = "/api/v1/namespaces/kube-system/pods";

/// The node's operating system and its image, from `status.nodeInfo`.
pub struct NodeOs {
    pub os: Option<String>,
    pub image: Option<String>,
}

impl NodeOs {
    pub fn of(node: &Value) -> Self {
        let info = &node["status"]["nodeInfo"];
        let text = |name: &str| info[name].as_str().map(str::to_string);
        Self {
            os: text("operatingSystem"),
            image: text("osImage"),
        }
    }
}

/// The pod of contracts/node-shell.md "The pod". `None` for the OS when the
/// node gives none, which is taken for Linux with a log warning.
pub fn pod(
    name: &str,
    node: &str,
    os: &NodeOs,
    image: Option<&str>,
    pull_secret: Option<&str>,
    log: &Log,
) -> Value {
    let (image, command, args, security) = match os.os.as_deref() {
        Some("windows") => (
            image.unwrap_or(WINDOWS_IMAGE),
            "cmd.exe",
            vec![
                "/c",
                "%CONTAINER_SANDBOX_MOUNT_POINT%\\Program Files\\PowerShell\\latest\\pwsh.exe",
                "-nol",
                "-wd",
                "C:\\",
            ],
            json!({
                "privileged": true,
                "windowsOptions": {
                    "hostProcess": true,
                    "runAsUserName": "NT AUTHORITY\\SYSTEM",
                },
            }),
        ),
        other => {
            if other != Some("linux") {
                log(
                    "[NODE-SHELL-SESSION]: could not determine node OS, falling back with assumption of linux",
                );
            }
            let nsenter = ["-t", "1", "-m", "-u", "-i", "-n", "-p", "--"];
            let shell: &[&str] = if os
                .image
                .as_deref()
                .is_some_and(|image| image.starts_with("Bottlerocket OS"))
            {
                &["apiclient", "exec", "admin", "bash", "-l"]
            } else {
                // Not every host has bash.
                &[
                    "sh",
                    "-c",
                    "command -v bash >/dev/null && exec bash -l || exec sh -l",
                ]
            };
            (
                image.unwrap_or(LINUX_IMAGE),
                "nsenter",
                nsenter.iter().chain(shell).copied().collect(),
                json!({"privileged": true}),
            )
        }
    };
    let mut spec = json!({
        "nodeName": node,
        "restartPolicy": "Never",
        "terminationGracePeriodSeconds": 0,
        "hostPID": true,
        "hostIPC": true,
        "hostNetwork": true,
        "tolerations": [{"operator": "Exists"}],
        "priorityClassName": "system-node-critical",
        "containers": [{
            "name": "shell",
            "image": image,
            "securityContext": security,
            "command": [command],
            "args": args,
            "stdin": true,
            "stdinOnce": true,
            "tty": true,
        }],
    });
    if let Some(secret) = pull_secret {
        spec["imagePullSecrets"] = json!([{ "name": secret }]);
    }
    json!({
        "apiVersion": "v1",
        "kind": "Pod",
        "metadata": {"name": name, "namespace": "kube-system"},
        "spec": spec,
    })
}

/// The message of an error of the API server, as `response.body.message`
/// gives it, else the error itself.
pub fn message_of(error: &ClientError) -> String {
    if let ClientError::Status { error: text, .. } = error
        && let Ok(body) = serde_json::from_str::<Value>(text)
        && let Some(message) = body["message"].as_str()
    {
        return message.to_string();
    }
    error.to_string()
}

/// The node's operating system; an unknown node is an error.
pub async fn node_os(client: &ClusterClient, node: &str) -> Result<NodeOs, String> {
    match client.get_json(&format!("/api/v1/nodes/{node}")).await {
        Ok(node) => Ok(NodeOs::of(&node)),
        Err(error) if error.status_code() == Some(404) => {
            Err(format!("No node with name={node} found"))
        }
        Err(error) => Err(message_of(&error)),
    }
}

pub async fn create(client: &ClusterClient, pod: &Value) -> Result<(), String> {
    client
        .request_json(Method::POST, PODS, Some(pod))
        .await
        .map(|_| ())
        .map_err(|error| message_of(&error))
}

/// Watches the pod until it runs: an error for a pod that failed, for a
/// watch that ended or failed, and after [`WAIT_LIMIT`].
pub async fn wait_running(client: &ClusterClient, name: &str) -> Result<(), String> {
    tokio::time::timeout(WAIT_LIMIT, watch(client, name))
        .await
        .unwrap_or_else(|_| Err("Pod creation timed out".into()))
}

async fn watch(client: &ClusterClient, name: &str) -> Result<(), String> {
    let request = Request::builder()
        .method(Method::GET)
        .uri(format!(
            "{PODS}?watch=true&fieldSelector=metadata.name%3D{name}"
        ))
        .body(Vec::new())
        .map_err(|error| error.to_string())?;
    let response = client
        .send(request)
        .await
        .map_err(|error| message_of(&error))?;
    let status = response.status();
    let mut body = response.into_body();
    if !status.is_success() {
        let bytes = body
            .collect()
            .await
            .map(|collected| collected.to_bytes())
            .unwrap_or_default();
        return Err(message_of(&ClientError::Status {
            status: status.as_u16(),
            error: String::from_utf8_lossy(&bytes).trim().to_string(),
        }));
    }
    let mut pending = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| error.to_string())?;
        let Some(data) = frame.data_ref() else {
            continue;
        };
        pending.extend_from_slice(data);
        while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            let Ok(event) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            let pod = &event["object"];
            if pod["metadata"]["name"] != name {
                continue;
            }
            match pod["status"]["phase"].as_str() {
                Some("Running") => return Ok(()),
                Some("Failed") => return Err(failure(&pod["status"])),
                _ => {}
            }
        }
    }
    // The watch ended before the pod ran.
    Err("unknown error".into())
}

/// `Failed to be created: ` and the status's message, else the reason and
/// exit code of the container that terminated.
fn failure(status: &Value) -> String {
    let message = status["message"].as_str().filter(|text| !text.is_empty());
    let terminated = status["containerStatuses"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|container| container["state"]["terminated"].as_object());
    let reason = terminated.map(|terminated| {
        format!(
            "{} (exit code {})",
            terminated
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("terminated"),
            terminated.get("exitCode").unwrap_or(&Value::Null)
        )
    });
    format!(
        "Failed to be created: {}",
        message
            .map(str::to_string)
            .or(reason)
            .unwrap_or_else(|| "unknown error".into())
    )
}

/// Deletes the pod, through a client that reaches the API server after the
/// cluster's disconnect too; a failure is logged.
pub async fn delete(clusters: &Clusters, cluster: &str, name: &str, log: &Log) {
    let deleted = match clusters.own_client(cluster).await {
        Ok(client) => client
            .request_json(Method::DELETE, &format!("{PODS}/{name}"), None)
            .await
            .map(|_| ()),
        Err(error) => Err(error),
    };
    if let Err(error) = deleted {
        log(&format!(
            "[NODE-SHELL]: failed to remove pod shell {name}: {}",
            message_of(&error)
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn logged() -> (Log, Arc<Mutex<Vec<String>>>) {
        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = Arc::clone(&lines);
        (
            Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_string())),
            lines,
        )
    }

    fn os(os: Option<&str>, image: Option<&str>) -> NodeOs {
        NodeOs {
            os: os.map(str::to_string),
            image: image.map(str::to_string),
        }
    }

    // pc/main/shell-session/node-shell-session/technical.test.ts (research R17)

    #[test]
    fn a_linux_node_runs_bash_or_sh_through_nsenter_in_alpine() {
        let (log, lines) = logged();
        let pod = pod(
            "node-shell-x",
            "n1",
            &os(Some("linux"), Some("Ubuntu")),
            None,
            None,
            &log,
        );
        assert_eq!(
            pod["metadata"],
            json!({"name": "node-shell-x", "namespace": "kube-system"})
        );
        let spec = &pod["spec"];
        assert_eq!(spec["nodeName"], "n1");
        assert_eq!(spec["restartPolicy"], "Never");
        assert_eq!(spec["terminationGracePeriodSeconds"], 0);
        assert_eq!(spec["hostPID"], true);
        assert_eq!(spec["hostIPC"], true);
        assert_eq!(spec["hostNetwork"], true);
        assert_eq!(spec["tolerations"], json!([{"operator": "Exists"}]));
        assert_eq!(spec["priorityClassName"], "system-node-critical");
        assert!(spec.get("imagePullSecrets").is_none());
        let container = &spec["containers"][0];
        assert_eq!(container["name"], "shell");
        assert_eq!(container["image"], LINUX_IMAGE);
        assert_eq!(container["securityContext"], json!({"privileged": true}));
        assert_eq!(container["command"], json!(["nsenter"]));
        assert_eq!(
            container["args"],
            json!([
                "-t",
                "1",
                "-m",
                "-u",
                "-i",
                "-n",
                "-p",
                "--",
                "sh",
                "-c",
                "command -v bash >/dev/null && exec bash -l || exec sh -l"
            ])
        );
        assert_eq!(
            (
                &container["stdin"],
                &container["stdinOnce"],
                &container["tty"]
            ),
            (&json!(true), &json!(true), &json!(true))
        );
        assert!(lines.lock().unwrap().is_empty());
    }

    #[test]
    fn a_bottlerocket_node_runs_the_admin_container_with_the_cluster_s_image_and_secret() {
        let (log, _) = logged();
        let pod = pod(
            "p",
            "n1",
            &os(Some("linux"), Some("Bottlerocket OS 1.20")),
            Some("registry.local/shell:1"),
            Some("pull-secret"),
            &log,
        );
        let container = &pod["spec"]["containers"][0];
        assert_eq!(container["image"], "registry.local/shell:1");
        assert_eq!(
            container["args"],
            json!([
                "-t",
                "1",
                "-m",
                "-u",
                "-i",
                "-n",
                "-p",
                "--",
                "apiclient",
                "exec",
                "admin",
                "bash",
                "-l"
            ])
        );
        assert_eq!(
            pod["spec"]["imagePullSecrets"],
            json!([{"name": "pull-secret"}])
        );
    }

    #[test]
    fn a_windows_node_runs_powershell_as_a_host_process() {
        let (log, _) = logged();
        let pod = pod("p", "w1", &os(Some("windows"), None), None, None, &log);
        let container = &pod["spec"]["containers"][0];
        assert_eq!(container["image"], WINDOWS_IMAGE);
        assert_eq!(container["command"], json!(["cmd.exe"]));
        assert_eq!(
            container["args"][1],
            "%CONTAINER_SANDBOX_MOUNT_POINT%\\Program Files\\PowerShell\\latest\\pwsh.exe"
        );
        assert_eq!(
            container["securityContext"]["windowsOptions"],
            json!({"hostProcess": true, "runAsUserName": "NT AUTHORITY\\SYSTEM"})
        );
    }

    #[test]
    fn a_node_of_no_known_os_is_taken_for_linux_with_a_warning() {
        let (log, lines) = logged();
        let pod = pod("p", "n1", &os(None, None), None, None, &log);
        assert_eq!(pod["spec"]["containers"][0]["command"], json!(["nsenter"]));
        assert_eq!(
            *lines.lock().unwrap(),
            [
                "[NODE-SHELL-SESSION]: could not determine node OS, falling back with assumption of linux"
            ]
        );
    }

    #[test]
    fn a_failed_pod_gives_its_message_else_its_reason_and_exit_code() {
        assert_eq!(
            failure(&json!({"phase": "Failed", "message": "Pod was rejected"})),
            "Failed to be created: Pod was rejected"
        );
        assert_eq!(
            failure(&json!({"phase": "Failed", "containerStatuses": [
                {"state": {"terminated": {"reason": "Error", "exitCode": 127}}}
            ]})),
            "Failed to be created: Error (exit code 127)"
        );
        assert_eq!(
            failure(&json!({"phase": "Failed"})),
            "Failed to be created: unknown error"
        );
    }

    #[test]
    fn an_api_error_gives_the_message_of_its_status() {
        let error = ClientError::Status {
            status: 403,
            error: json!({"kind": "Status", "message": "pods is forbidden"}).to_string(),
        };
        assert_eq!(message_of(&error), "pods is forbidden");
        let error = ClientError::Status {
            status: 500,
            error: "plain text".into(),
        };
        assert_eq!(message_of(&error), "plain text");
    }
}
