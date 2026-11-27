/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! Applying, patching, applying and deleting all (`specs/010-main-kube-tools`,
//! research R8, contracts/stack.md), ported from
//! `main/resource-applier/resource-applier.ts`, the routes of
//! `main/routes/resource-applier` and the handlers of `main/kubectl`.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncRead, AsyncReadExt};

use super::proxy_kubeconfig::ProxyKubeconfig;
use crate::catalog::kubeconfig::parse_yaml;
use crate::foundation::shell_env::Env;
use crate::messaging::Log;

/// Node's `maxBuffer` of `execFile`, which the Electron build leaves at its
/// default, for stdout and for stderr each.
pub const OUTPUT_LIMIT: usize = 1024 * 1024;

const LAST_APPLIED: &str = "kubectl.kubernetes.io/last-applied-configuration";

/// What `execFile` fails with: what the command wrote on stderr, and Node's
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecError {
    pub stderr: String,
    pub message: String,
}

impl ExecError {
    /// `error.stderr || error.message`, as the applier reports a failure.
    pub fn text(&self) -> String {
        if self.stderr.is_empty() {
            self.message.clone()
        } else {
            self.stderr.clone()
        }
    }
}

/// The name Node gives an error of `spawn`.
fn spawn_message(file: &Path, error: &std::io::Error) -> String {
    let code = match error.raw_os_error() {
        Some(libc::ENOENT) => "ENOENT".to_string(),
        Some(libc::EACCES) => "EACCES".to_string(),
        _ => return error.to_string(),
    };
    format!("spawn {} {code}", file.display())
}

async fn read_capped(mut reader: impl AsyncRead + Unpin) -> (Vec<u8>, bool) {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => return (bytes, false),
            Ok(read) => {
                bytes.extend_from_slice(&buffer[..read]);
                if bytes.len() > OUTPUT_LIMIT {
                    bytes.truncate(OUTPUT_LIMIT);
                    return (bytes, true);
                }
            }
        }
    }
}

/// `execFile(file, args, {env})`: stdout on success; else stderr and Node's
/// message, `Command failed: <file> <args>\n<stderr>`, or the limit's.
pub async fn exec(file: &Path, args: &[String], env: &Env) -> Result<String, ExecError> {
    let spawned = tokio::process::Command::new(file)
        .args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            return Err(ExecError {
                stderr: String::new(),
                message: spawn_message(file, &error),
            });
        }
    };
    let stdout = child.stdout.take().expect("a piped stdout");
    let stderr = child.stderr.take().expect("a piped stderr");
    let ((out, out_over), (err, err_over)) = tokio::join!(read_capped(stdout), read_capped(stderr));
    let stderr = String::from_utf8_lossy(&err).into_owned();
    if out_over || err_over {
        let _ = child.kill().await;
        return Err(ExecError {
            stderr,
            message: format!(
                "{} maxBuffer length exceeded",
                if out_over { "stdout" } else { "stderr" }
            ),
        });
    }
    let status = child.wait().await;
    match status {
        Ok(status) if status.success() => Ok(String::from_utf8_lossy(&out).into_owned()),
        _ => {
            let command = std::iter::once(file.display().to_string())
                .chain(args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            Err(ExecError {
                message: format!("Command failed: {command}\n{stderr}"),
                stderr,
            })
        }
    }
}

/// `sanitizeObject`: the manifest read as one YAML document, without its
/// `status`, `metadata.resourceVersion` and last-applied annotation, and
/// written again. A manifest that is not one document fails, with the core's
/// own words for the Electron build's parser error (FR-001).
pub fn sanitize(manifest: &str) -> Result<String, String> {
    let value = parse_yaml(manifest)?;
    let Some(mut value) = value.filter(|value| !value.is_null()) else {
        return Err("the manifest holds no YAML document".into());
    };
    if let Some(object) = value.as_object_mut() {
        object.remove("status");
        if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
            metadata.remove("resourceVersion");
            if let Some(annotations) = metadata
                .get_mut("annotations")
                .and_then(Value::as_object_mut)
            {
                annotations.remove(LAST_APPLIED);
            }
        }
    }
    serde_saphyr::to_string(&value).map_err(|error| error.to_string())
}

/// A fresh directory for the manifests of one run, readable by the user
/// alone, removed when it is dropped.
struct ManifestDir(PathBuf);

impl ManifestDir {
    fn new(temp: &Path) -> Result<Self, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
        let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let dir = temp.join(name);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|error| error.to_string())?;
        Ok(Self(dir))
    }

    fn write(&self, name: &str, content: &str) -> Result<PathBuf, String> {
        let path = self.0.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut file| file.write_all(content.as_bytes()))
            .map_err(|error| error.to_string())?;
        Ok(path)
    }
}

impl Drop for ManifestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a kubectl run of the applier needs.
pub struct Run<'a> {
    pub kubectl: &'a Path,
    pub access: &'a ProxyKubeconfig,
    /// The environment of the tool, the secret included.
    pub env: &'a Env,
    /// The system's temporary directory.
    pub temp: &'a Path,
    pub log: &'a Log,
}

impl Run<'_> {
    /// `--kubeconfig <proxy kubeconfig> --cache-dir <cache>`.
    fn kubeconfig_args(&self) -> Vec<String> {
        vec![
            "--kubeconfig".into(),
            self.access.kubeconfig.to_string_lossy().into_owned(),
            "--cache-dir".into(),
            self.access.cache.to_string_lossy().into_owned(),
        ]
    }
}

/// `create`: the manifest sanitized, then `kubectl apply`. `Err` of the
/// outer result is a failure before kubectl, which the route answers with
/// `500`; the inner one is kubectl's.
pub async fn create(run: &Run<'_>, manifest: &str) -> Result<Result<String, String>, String> {
    let content = sanitize(manifest)?;
    let dir = ManifestDir::new(run.temp)?;
    let file = dir.write("resource.yaml", &content)?;
    let args: Vec<String> = std::iter::once("apply".to_string())
        .chain(run.kubeconfig_args())
        .chain(["-o", "json", "-f"].map(str::to_string))
        .chain(std::iter::once(file.to_string_lossy().into_owned()))
        .collect();
    (run.log)(&format!(
        "debug: shooting manifests with {} {}",
        run.kubectl.display(),
        json!(args)
    ));
    Ok(exec(run.kubectl, &args, run.env)
        .await
        .map_err(|error| error.text()))
}

/// `patch`: `kubectl patch` with a JSON patch; kubectl's failure is the
/// error, as the Electron build throws it.
pub async fn patch(
    run: &Run<'_>,
    name: &str,
    kind: &str,
    patch: &Value,
    namespace: Option<&str>,
) -> Result<String, String> {
    let mut args = run.kubeconfig_args();
    args.extend(["patch".into(), kind.into(), name.into()]);
    if let Some(namespace) = namespace.filter(|namespace| !namespace.is_empty()) {
        args.extend(["--namespace".into(), namespace.into()]);
    }
    args.extend([
        "--type".into(),
        "json".into(),
        "--patch".into(),
        patch.to_string(),
        "-o".into(),
        "json".into(),
    ]);
    exec(run.kubectl, &args, run.env)
        .await
        .map_err(|error| error.text())
}

/// `kubectlCmdAll`: every resource as `<index>.yaml` in one directory, then
/// `kubectl <command>`; a failure keeps what stderr says after its first
/// `.yaml": `, else Node's message.
pub async fn all(
    run: &Run<'_>,
    command: &str,
    resources: &[String],
    extra_args: &[String],
) -> Result<String, String> {
    let dir = ManifestDir::new(run.temp)?;
    for (index, resource) in resources.iter().enumerate() {
        dir.write(&format!("{index}.yaml"), resource)?;
    }
    let args: Vec<String> = std::iter::once(command.to_string())
        .chain(run.kubeconfig_args())
        .chain(extra_args.iter().cloned())
        .chain(["-f".to_string(), dir.0.to_string_lossy().into_owned()])
        .collect();
    (run.log)(&format!(
        "[RESOURCE-APPLIER] running kubectl {}",
        json!(args)
    ));
    match exec(run.kubectl, &args, run.env).await {
        Ok(stdout) => Ok(stdout),
        Err(error) => {
            (run.log)(&format!(
                "error: [RESOURCE-APPLIER] kubectl errored: {}",
                error.message
            ));
            Err(error
                .stderr
                .split(".yaml\": ")
                .nth(1)
                .filter(|part| !part.is_empty())
                .map_or(error.message, str::to_string))
        }
    }
}

/// `{callWasSuccessful, response}` or `{callWasSuccessful, error}`.
pub fn result_json(result: Result<String, String>) -> Value {
    match result {
        Ok(response) => json!({"callWasSuccessful": true, "response": response}),
        Err(error) => json!({"callWasSuccessful": false, "error": error}),
    }
}

/// Joi's `ValidationError` of one detail, as `JSON.stringify` writes it.
pub fn joi_error(
    original: &Value,
    message: &str,
    path: &[&str],
    kind: &str,
    context: Value,
) -> Value {
    json!({
        "_original": original,
        "details": [{
            "message": message,
            "path": path,
            "type": kind,
            "context": context,
        }],
    })
}

/// `Joi.string()` of the body of `POST /api/stack`.
pub fn validate_manifest(payload: &Value) -> Result<&str, Value> {
    payload.as_str().ok_or_else(|| {
        joi_error(
            payload,
            "\"value\" must be a string",
            &[],
            "string.base",
            json!({"label": "value", "value": payload}),
        )
    })
}

/// The body of `PATCH /api/stack`, valid.
pub struct PatchBody<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub ns: Option<&'a str>,
    pub patch: Option<&'a Value>,
}

/// The rules of `patchResourcePayloadValidator`, checked in Joi's order, the
/// first broken one reported.
pub fn validate_patch(payload: &Value) -> Result<PatchBody<'_>, Value> {
    let Some(object) = payload.as_object() else {
        return Err(joi_error(
            payload,
            "\"value\" must be of type object",
            &[],
            "object.base",
            json!({"label": "value", "value": payload, "type": "object"}),
        ));
    };
    let string = |key: &'static str, required: bool| -> Result<Option<&str>, Value> {
        match object.get(key) {
            None if required => Err(joi_error(
                payload,
                &format!("\"{key}\" is required"),
                &[key],
                "any.required",
                json!({"label": key, "key": key}),
            )),
            None => Ok(None),
            Some(Value::String(text)) if text.is_empty() => Err(joi_error(
                payload,
                &format!("\"{key}\" is not allowed to be empty"),
                &[key],
                "string.empty",
                json!({"label": key, "value": "", "key": key}),
            )),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(other) => Err(joi_error(
                payload,
                &format!("\"{key}\" must be a string"),
                &[key],
                "string.base",
                json!({"label": key, "value": other, "key": key}),
            )),
        }
    };
    let name = string("name", true)?.unwrap_or_default();
    let kind = string("kind", true)?.unwrap_or_default();
    let ns = string("ns", false)?;
    let patch = match object.get("patch") {
        None => None,
        Some(value @ Value::Array(_)) => Some(value),
        Some(other) => {
            return Err(joi_error(
                payload,
                "\"patch\" must be an array",
                &["patch"],
                "array.base",
                json!({"label": "patch", "value": other, "key": "patch"}),
            ));
        }
    };
    if let Some((key, value)) = object
        .iter()
        .find(|(key, _)| !["name", "kind", "ns", "patch"].contains(&key.as_str()))
    {
        return Err(joi_error(
            payload,
            &format!("\"{key}\" is not allowed"),
            &[key],
            "object.unknown",
            json!({"child": key, "label": key, "value": value, "key": key}),
        ));
    }
    Ok(PatchBody {
        name,
        kind,
        ns,
        patch,
    })
}

/// `{clusterId, resources, extraArgs}` of `kubectl-apply-all` and
/// `kubectl-delete-all`.
pub struct AllRequest {
    pub cluster_id: String,
    pub resources: Vec<String>,
    /// `None` when the request has no `extraArgs`.
    pub extra_args: Option<Vec<String>>,
}

impl AllRequest {
    pub fn from_value(value: &Value) -> Self {
        let empty = Map::new();
        let object = value.as_object().unwrap_or(&empty);
        let strings = |key: &str| {
            object.get(key).and_then(Value::as_array).map(|items| {
                items
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .map_or_else(|| item.to_string(), str::to_string)
                    })
                    .collect::<Vec<_>>()
            })
        };
        Self {
            cluster_id: object
                .get("clusterId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            resources: strings("resources").unwrap_or_default(),
            extra_args: strings("extraArgs"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Arc, Mutex};

    use crate::cluster::fake_api::{FakeKubectl, kubectl_commands, temp_dir, write_fake_kubectl};

    struct Setup {
        dir: PathBuf,
        kubectl: PathBuf,
        access: ProxyKubeconfig,
        env: Env,
        temp: PathBuf,
        log: Log,
        lines: Arc<Mutex<Vec<String>>>,
    }

    fn setup(kubectl: FakeKubectl) -> Setup {
        let dir = temp_dir("applier");
        let path = write_fake_kubectl(&dir, "kubectl", &kubectl);
        let temp = dir.join("tmp");
        fs::create_dir_all(&temp).unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&lines);
        let mut env: Env = [("PATH", "/usr/bin:/bin"), ("FREELENS_TEST_MARK", "shell")]
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        env = super::super::env::with_access(&env, &dir.join("kubecache-id"), "some-secret");
        Setup {
            access: ProxyKubeconfig {
                kubeconfig: dir.join("kubeconfig-id"),
                cache: dir.join("kubecache-id"),
            },
            kubectl: path,
            dir,
            env,
            temp,
            log: Arc::new(move |line: &str| kept.lock().unwrap().push(line.to_string())),
            lines,
        }
    }

    fn run(setup: &Setup) -> Run<'_> {
        Run {
            kubectl: &setup.kubectl,
            access: &setup.access,
            env: &setup.env,
            temp: &setup.temp,
            log: &setup.log,
        }
    }

    fn sha256(text: &str) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn temp_is_empty(setup: &Setup) -> bool {
        fs::read_dir(&setup.temp).unwrap().next().is_none()
    }

    // pc/main/resource-applier/resource-applier.test.ts

    #[tokio::test]
    async fn patches_with_the_proxy_kubeconfig_and_its_cache_directory() {
        let setup = setup(FakeKubectl::of("v1.37.2", "{\"kind\":\"Pod\"}"));
        let patched = patch(
            &run(&setup),
            "some-pod",
            "Pod",
            &json!([{"op": "replace", "path": "/spec/x", "value": 1}]),
            Some("default"),
        )
        .await;
        assert_eq!(patched.unwrap().trim(), "{\"kind\":\"Pod\"}");
        let calls = kubectl_commands(&setup.dir, "kubectl");
        assert_eq!(
            calls.len(),
            1,
            "no version check apart from getting the path"
        );
        let kubeconfig = setup.access.kubeconfig.display().to_string();
        let cache = setup.access.cache.display().to_string();
        assert_eq!(
            calls[0].args,
            [
                "--kubeconfig",
                kubeconfig.as_str(),
                "--cache-dir",
                cache.as_str(),
                "patch",
                "Pod",
                "some-pod",
                "--namespace",
                "default",
                "--type",
                "json",
                "--patch",
                "[{\"op\":\"replace\",\"path\":\"/spec/x\",\"value\":1}]",
                "-o",
                "json",
            ]
        );
        assert_eq!(calls[0].kubecachedir.as_deref(), Some(cache.as_str()));
        assert_eq!(calls[0].token_sha256, Some(sha256("some-secret")));
        assert_eq!(calls[0].mark, "shell");
    }

    #[tokio::test]
    async fn applies_with_the_proxy_kubeconfig_and_its_cache_directory() {
        let setup = setup(FakeKubectl::of("v1.37.2", "{\"kind\":\"ConfigMap\"}"));
        let applied = create(
            &run(&setup),
            "apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: x\n",
        )
        .await
        .unwrap();
        assert_eq!(applied.unwrap().trim(), "{\"kind\":\"ConfigMap\"}");
        let calls = kubectl_commands(&setup.dir, "kubectl");
        assert_eq!(calls.len(), 1);
        let args = &calls[0].args;
        assert_eq!(
            &args[..5],
            [
                "apply",
                "--kubeconfig",
                &setup.access.kubeconfig.display().to_string(),
                "--cache-dir",
                &setup.access.cache.display().to_string()
            ]
        );
        assert_eq!(&args[5..8], ["-o", "json", "-f"]);
        assert!(args[8].ends_with("/resource.yaml"));
        assert_eq!(calls[0].modes, [("resource.yaml".to_string(), 0o600)]);
        assert!(temp_is_empty(&setup), "the directory is removed");
        let input = fs::read_to_string(setup.dir.join("kubectl.input.1")).unwrap();
        assert_eq!(
            parse_yaml(&input).unwrap().unwrap(),
            json!({"apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "x"}})
        );
    }

    // FR-001, research R8

    #[test]
    fn the_status_the_resource_version_and_the_last_applied_annotation_are_left_out() {
        let sanitized = sanitize(
            "apiVersion: v1
kind: ConfigMap
metadata:
  name: x
  resourceVersion: \"42\"
  labels: {a: b}
  annotations:
    kubectl.kubernetes.io/last-applied-configuration: '{}'
    kept: yes
data: {k: v}
status: {phase: Active}
",
        )
        .unwrap();
        assert_eq!(
            parse_yaml(&sanitized).unwrap().unwrap(),
            json!({"apiVersion": "v1", "kind": "ConfigMap",
                   "metadata": {"name": "x", "labels": {"a": "b"}, "annotations": {"kept": "yes"}},
                   "data": {"k": "v"}})
        );
    }

    #[test]
    fn a_manifest_that_is_not_one_document_fails_and_others_pass_to_kubectl() {
        assert!(sanitize("").is_err());
        assert!(sanitize("# only a comment\n").is_err());
        assert!(sanitize("~\n").is_err());
        assert!(sanitize("kind: [").is_err());
        assert!(sanitize("a: 1\n---\nb: 2\n").is_err());
        // js-yaml loads these and kubectl refuses them.
        assert!(sanitize("just text\n").is_ok());
        assert!(sanitize("- a\n- b\n").is_ok());
    }

    #[tokio::test]
    async fn a_failure_before_kubectl_runs_nothing() {
        let setup = setup(FakeKubectl::of("v1.37.2", ""));
        assert!(create(&run(&setup), "kind: [").await.is_err());
        assert!(kubectl_commands(&setup.dir, "kubectl").is_empty());
        assert!(temp_is_empty(&setup));
    }

    #[tokio::test]
    async fn the_error_is_stderr_else_node_s_message() {
        let mut failing = FakeKubectl::of("v1.37.2", "");
        failing.code = 1;
        failing.stderr = "error: something went wrong".into();
        let with_stderr = setup(failing.clone());
        let applied = create(&run(&with_stderr), "kind: ConfigMap\n")
            .await
            .unwrap();
        assert_eq!(applied.unwrap_err().trim(), "error: something went wrong");
        assert!(temp_is_empty(&with_stderr));

        failing.stderr = String::new();
        let silent = setup(failing);
        let error = patch(&run(&silent), "x", "Pod", &json!([]), None)
            .await
            .unwrap_err();
        assert!(
            error.starts_with(&format!(
                "Command failed: {} --kubeconfig ",
                silent.kubectl.display()
            )),
            "{error}"
        );
        assert!(error.ends_with("-o json\n"), "{error}");
    }

    #[tokio::test]
    async fn a_kubectl_that_cannot_start_fails_with_node_s_spawn_message() {
        let setup = setup(FakeKubectl::of("v1.37.2", ""));
        let missing = setup.dir.join("missing-kubectl");
        let run = Run {
            kubectl: &missing,
            ..run(&setup)
        };
        let error = patch(&run, "x", "Pod", &json!([]), None).await.unwrap_err();
        assert_eq!(error, format!("spawn {} ENOENT", missing.display()));
        let applied = create(&run, "kind: ConfigMap\n").await.unwrap();
        assert!(applied.is_err());
        assert!(temp_is_empty(&setup));
    }

    #[tokio::test]
    async fn more_than_a_mebibyte_of_output_fails_with_the_limit_s_message() {
        let mut big = FakeKubectl::of("v1.37.2", "");
        big.extra_stdout = OUTPUT_LIMIT + 10;
        let setup = setup(big);
        let error = patch(&run(&setup), "x", "Pod", &json!([]), None)
            .await
            .unwrap_err();
        assert_eq!(error, "stdout maxBuffer length exceeded");
    }

    #[tokio::test]
    async fn apply_all_writes_each_resource_and_keeps_the_part_of_the_error_after_the_file() {
        let mut failing = FakeKubectl::of("v1.37.2", "");
        failing.code = 1;
        failing.stderr =
            "error: error validating \"/tmp/x/1.yaml\": error validating data: kind not set".into();
        let setup = setup(failing);
        let error = all(
            &run(&setup),
            "apply",
            &["a: 1\n".into(), "b: 2\n".into()],
            &["-o".into(), "json".into()],
        )
        .await
        .unwrap_err();
        assert_eq!(error.trim(), "error validating data: kind not set");
        let calls = kubectl_commands(&setup.dir, "kubectl");
        assert_eq!(
            calls[0].modes,
            [("0.yaml".to_string(), 0o600), ("1.yaml".to_string(), 0o600)]
        );
        assert_eq!(&calls[0].args[5..7], ["-o", "json"]);
        assert_eq!(calls[0].args[7], "-f");
        assert!(temp_is_empty(&setup));
        assert!(
            setup
                .lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.starts_with("error: [RESOURCE-APPLIER] kubectl errored"))
        );
    }

    #[test]
    fn the_manifest_directory_is_readable_by_the_user_alone() {
        let temp = temp_dir("manifests");
        let dir = ManifestDir::new(&temp).unwrap();
        let mode = fs::metadata(&dir.0).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let kept = dir.0.clone();
        drop(dir);
        assert!(!kept.exists());
    }

    #[test]
    fn a_post_body_that_is_not_a_string_gets_joi_s_error() {
        assert_eq!(validate_manifest(&json!("kind: Pod")), Ok("kind: Pod"));
        assert_eq!(
            validate_manifest(&json!(42)).unwrap_err().to_string(),
            r#"{"_original":42,"details":[{"message":"\"value\" must be a string","path":[],"type":"string.base","context":{"label":"value","value":42}}]}"#
        );
    }

    #[test]
    fn the_patch_rules_report_the_first_broken_one_as_joi_does() {
        let message = |payload: Value| {
            validate_patch(&payload)
                .err()
                .map(|error| error["details"][0]["message"].as_str().unwrap().to_string())
        };
        assert_eq!(
            message(json!([])),
            Some("\"value\" must be of type object".into())
        );
        assert_eq!(
            message(json!({"kind": "Pod"})),
            Some("\"name\" is required".into())
        );
        assert_eq!(
            message(json!({"name": 1, "kind": "Pod"})),
            Some("\"name\" must be a string".into())
        );
        assert_eq!(
            message(json!({"name": "", "kind": "Pod"})),
            Some("\"name\" is not allowed to be empty".into())
        );
        assert_eq!(
            message(json!({"name": "x"})),
            Some("\"kind\" is required".into())
        );
        assert_eq!(
            message(json!({"name": "x", "kind": "Pod", "ns": 3})),
            Some("\"ns\" must be a string".into())
        );
        assert_eq!(
            message(json!({"name": "x", "kind": "Pod", "patch": {}})),
            Some("\"patch\" must be an array".into())
        );
        assert_eq!(
            message(json!({"name": "x", "kind": "Pod", "other": 1})),
            Some("\"other\" is not allowed".into())
        );
        assert_eq!(
            message(json!({"name": "x", "kind": "Pod", "patch": [{"op": "add"}]})),
            None
        );
        assert_eq!(message(json!({"name": "x", "kind": "Pod"})), None);
        assert_eq!(
            validate_patch(&json!({"kind": "Pod"}))
                .err()
                .unwrap()
                .to_string(),
            r#"{"_original":{"kind":"Pod"},"details":[{"message":"\"name\" is required","path":["name"],"type":"any.required","context":{"label":"name","key":"name"}}]}"#
        );
    }

    #[test]
    fn an_all_request_without_extra_arguments_says_so() {
        let request = AllRequest::from_value(&json!({"clusterId": "c", "resources": ["a"]}));
        assert_eq!(request.cluster_id, "c");
        assert_eq!(request.resources, ["a"]);
        assert_eq!(request.extra_args, None);
        let request =
            AllRequest::from_value(&json!({"clusterId": "c", "resources": [], "extraArgs": []}));
        assert_eq!(request.extra_args, Some(Vec::new()));
    }
}
