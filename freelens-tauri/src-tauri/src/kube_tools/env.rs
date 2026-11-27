/*
 * Copyright (c) Freelens Authors. All rights reserved.
 * Licensed under MIT License. See LICENSE in root directory for more information.
 */

//! The kube tools of C15 and the environment of a tool (`specs/010-main-kube-tools`,
//! research R9), ported from `main/kube-tools/kube-tools.ts`,
//! `resolve-kube-tools.injectable.ts` and
//! `with-freelens-proxy-credential-env.injectable.ts`, for macOS.

use std::path::{Path, PathBuf};

use crate::foundation::shell_env::Env;

/// The variable that carries the secret of the access to a tool.
pub const TOKEN_VARIABLE: &str = "FREELENS_PROXY_TOKEN";

/// The kubectl and helm a tool or terminal runs, and the directories put
/// around the user's `PATH`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    pub kubectl: PathBuf,
    pub helm: PathBuf,
    pub path_prefix: Vec<PathBuf>,
    pub path_suffix: Vec<PathBuf>,
}

/// The proxy kubeconfig a tool reaches its cluster with, and the secret.
pub struct ClusterAccess<'a> {
    pub kubeconfig: &'a Path,
    pub cache: &'a Path,
    pub secret: &'a str,
}

/// `base` with the cache directory and the secret of a tool that runs
/// against a proxy kubeconfig (`withFreelensProxyCredentialEnv` over
/// `{...process.env, KUBECACHEDIR}`). The one place the secret is put into an
/// environment.
pub fn with_access(base: &Env, cache: &Path, secret: &str) -> Env {
    let mut env = base.clone();
    env.insert("KUBECACHEDIR".into(), cache.to_string_lossy().into_owned());
    env.insert(TOKEN_VARIABLE.into(), secret.into());
    env
}

/// `surroundPath`: the prefix, the user's `PATH`, then the suffix, without
/// an empty entry.
pub fn surround_path(env: &mut Env, prefix: &[PathBuf], suffix: &[PathBuf]) {
    let user = env.remove("PATH");
    let entries: Vec<String> = prefix
        .iter()
        .map(|dir| dir.to_string_lossy().into_owned())
        .chain(user)
        .chain(suffix.iter().map(|dir| dir.to_string_lossy().into_owned()))
        .filter(|entry| !entry.is_empty())
        .collect();
    env.insert("PATH".into(), entries.join(":"));
}

/// `composeKubeToolsEnvironment`: the base copied, never changed.
pub fn compose(
    base: &Env,
    tools: &Tools,
    access: Option<&ClusterAccess>,
    https_proxy: Option<&str>,
) -> Env {
    let mut env = base.clone();
    if access.is_some() {
        env.retain(|key, _| !key.eq_ignore_ascii_case("kubeconfig"));
    }
    surround_path(&mut env, &tools.path_prefix, &tools.path_suffix);
    env.remove("DEBUG");
    if let Some(access) = access {
        env.insert(
            "KUBECONFIG".into(),
            access.kubeconfig.to_string_lossy().into_owned(),
        );
        env = with_access(&env, access.cache, access.secret);
    }
    if let Some(proxy) = https_proxy.filter(|proxy| !proxy.is_empty()) {
        env.insert("HTTPS_PROXY".into(), proxy.into());
    }
    let no_proxy = ["localhost", "127.0.0.1"]
        .into_iter()
        .map(str::to_string)
        .chain(env.get("NO_PROXY").cloned())
        .filter(|entry| !entry.is_empty())
        .collect::<Vec<_>>()
        .join(",");
    env.insert("NO_PROXY".into(), no_proxy);
    env
}

fn chosen(setting: Option<&str>) -> Option<PathBuf> {
    setting.filter(|path| !path.is_empty()).map(PathBuf::from)
}

/// The tools of a terminal outside any cluster (`withoutCluster`): the
/// user's kubectl only when downloading is off, as the Electron build
/// ignores the preference otherwise.
pub fn without_cluster(
    download: bool,
    kubectl_path: Option<&str>,
    helm_path: Option<&str>,
    bundled: &Path,
) -> Tools {
    Tools {
        kubectl: chosen(kubectl_path)
            .filter(|_| !download)
            .unwrap_or_else(|| bundled.join("kubectl")),
        helm: chosen(helm_path).unwrap_or_else(|| bundled.join("helm")),
        path_prefix: Vec::new(),
        path_suffix: vec![bundled.to_path_buf()],
    }
}

/// The tools of a cluster terminal (`forCluster`): the directory of the
/// version-matched kubectl in front when it is the one in use.
pub fn for_cluster(
    download: bool,
    kubectl: PathBuf,
    version_matched: &Path,
    helm_path: Option<&str>,
    bundled: &Path,
) -> Tools {
    let path_prefix = if download && kubectl == version_matched {
        version_matched
            .parent()
            .map(Path::to_path_buf)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    Tools {
        kubectl,
        helm: chosen(helm_path).unwrap_or_else(|| bundled.join("helm")),
        path_prefix,
        path_suffix: vec![bundled.to_path_buf()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn tools() -> Tools {
        without_cluster(true, None, None, Path::new("/bundled"))
    }

    fn access() -> ClusterAccess<'static> {
        ClusterAccess {
            kubeconfig: Path::new("/data/proxy-kubeconfigs/kubeconfig-id"),
            cache: Path::new("/data/proxy-kubeconfigs/kubecache-id"),
            secret: "some-secret",
        }
    }

    // pc/main/kube-tools/kube-tools.test.ts

    #[test]
    fn no_empty_path_entry_when_the_environment_has_no_path() {
        let env = compose(&base(&[]), &tools(), None, None);
        assert_eq!(env["PATH"], "/bundled");
    }

    #[test]
    fn a_cluster_gets_the_proxy_kubeconfig_its_cache_and_the_secret() {
        let env = compose(
            &base(&[
                ("KUBECONFIG", "/home/user/.kube/config"),
                ("PATH", "/usr/bin"),
            ]),
            &tools(),
            Some(&access()),
            None,
        );
        assert_eq!(env["KUBECONFIG"], "/data/proxy-kubeconfigs/kubeconfig-id");
        assert_eq!(env["KUBECACHEDIR"], "/data/proxy-kubeconfigs/kubecache-id");
        assert_eq!(env[TOKEN_VARIABLE], "some-secret");
    }

    #[test]
    fn no_secret_without_a_cluster() {
        let env = compose(
            &base(&[("KUBECONFIG", "/home/user/.kube/config")]),
            &tools(),
            None,
            None,
        );
        assert!(!env.contains_key(TOKEN_VARIABLE));
        assert!(!env.contains_key("KUBECACHEDIR"));
        assert_eq!(env["KUBECONFIG"], "/home/user/.kube/config");
    }

    #[test]
    fn a_child_process_gets_the_path_it_composes() {
        let env = compose(&base(&[("PATH", "/usr/bin:/bin")]), &tools(), None, None);
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", "printf %s \"$PATH\""])
            .env_clear()
            .envs(&env)
            .output()
            .unwrap();
        let path = String::from_utf8(output.stdout).unwrap();
        assert_eq!(path.split(':').next_back(), Some("/bundled"));
        assert_eq!(path, "/usr/bin:/bin:/bundled");
    }

    #[test]
    fn the_environment_it_is_given_is_not_changed() {
        let given = base(&[("PATH", "/usr/bin"), ("DEBUG", "1"), ("kubeconfig", "x")]);
        let kept = given.clone();
        let _ = compose(&given, &tools(), Some(&access()), Some("http://proxy:3128"));
        assert_eq!(given, kept);
    }

    // research R9

    #[test]
    fn every_kubeconfig_variable_goes_for_a_cluster_whatever_its_case() {
        let env = compose(
            &base(&[
                ("kubeconfig", "a"),
                ("KubeConfig", "b"),
                ("KUBECONFIG_EXTRA", "c"),
            ]),
            &tools(),
            Some(&access()),
            None,
        );
        assert!(!env.contains_key("kubeconfig"));
        assert!(!env.contains_key("KubeConfig"));
        assert_eq!(env["KUBECONFIG_EXTRA"], "c");
    }

    #[test]
    fn debug_goes_and_the_proxy_is_set_only_when_given() {
        let env = compose(
            &base(&[("DEBUG", "1"), ("HTTPS_PROXY", "mine")]),
            &tools(),
            None,
            None,
        );
        assert!(!env.contains_key("DEBUG"));
        assert_eq!(env["HTTPS_PROXY"], "mine");
        let env = compose(&base(&[]), &tools(), None, Some("http://proxy:3128"));
        assert_eq!(env["HTTPS_PROXY"], "http://proxy:3128");
    }

    #[test]
    fn no_proxy_starts_with_the_loopback_names() {
        let env = compose(&base(&[]), &tools(), None, None);
        assert_eq!(env["NO_PROXY"], "localhost,127.0.0.1");
        let env = compose(&base(&[("NO_PROXY", ".corp")]), &tools(), None, None);
        assert_eq!(env["NO_PROXY"], "localhost,127.0.0.1,.corp");
    }

    // pc/main/freelens-proxy/with-freelens-proxy-credential-env.test.ts

    #[test]
    fn a_tool_against_the_proxy_kubeconfig_carries_the_secret_and_keeps_its_path() {
        let given = base(&[("PATH", "/usr/bin")]);
        let env = with_access(&given, Path::new("/cache"), "some-secret");
        assert_eq!(env[TOKEN_VARIABLE], "some-secret");
        assert_eq!(env["KUBECACHEDIR"], "/cache");
        assert_eq!(env["PATH"], "/usr/bin");
        assert!(!given.contains_key(TOKEN_VARIABLE));
    }

    // resolve-kube-tools.injectable.ts

    #[test]
    fn without_a_cluster_the_user_s_kubectl_only_when_downloading_is_off() {
        let bundled = Path::new("/bundled");
        assert_eq!(
            without_cluster(true, Some("/my/kubectl"), None, bundled).kubectl,
            Path::new("/bundled/kubectl")
        );
        assert_eq!(
            without_cluster(false, Some("/my/kubectl"), None, bundled).kubectl,
            Path::new("/my/kubectl")
        );
        assert_eq!(
            without_cluster(false, Some(""), None, bundled).kubectl,
            Path::new("/bundled/kubectl")
        );
        let tools = without_cluster(true, None, Some("/my/helm"), bundled);
        assert_eq!(tools.helm, Path::new("/my/helm"));
        assert!(tools.path_prefix.is_empty());
        assert_eq!(tools.path_suffix, [PathBuf::from("/bundled")]);
        assert_eq!(
            without_cluster(true, None, None, bundled).helm,
            Path::new("/bundled/helm")
        );
    }

    #[test]
    fn for_a_cluster_the_version_directory_goes_in_front_only_when_its_kubectl_is_in_use() {
        let bundled = Path::new("/bundled");
        let matched = Path::new("/data/binaries/kubectl/1.36.6/kubectl");
        let tools = for_cluster(true, matched.to_path_buf(), matched, None, bundled);
        assert_eq!(
            tools.path_prefix,
            [PathBuf::from("/data/binaries/kubectl/1.36.6")]
        );
        assert_eq!(tools.path_suffix, [PathBuf::from("/bundled")]);
        let fallback = for_cluster(true, bundled.join("kubectl"), matched, None, bundled);
        assert!(fallback.path_prefix.is_empty());
        let off = for_cluster(false, matched.to_path_buf(), matched, None, bundled);
        assert!(off.path_prefix.is_empty());
    }
}
