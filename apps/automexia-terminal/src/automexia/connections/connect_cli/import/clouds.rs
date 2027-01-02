//! Asking a cloud's own command for its virtual machines.
//!
//! The person is signed in to `aws`, `gcloud` or `az` already and ran the import
//! themselves. Automexia starts that command with a fixed listing request and the
//! options the person added, reads what it prints, and never sees a credential.
//! What a cloud says about a machine is data: names and addresses are checked
//! like anything else a person could type.
use super::{ImportError, Machine, Reading};
use crate::automexia::{
    cli_process::{capture, Cancellation, Limits},
    connections::ssh_line::SshLine,
    local_tools::ToolSession,
};
use crate::cli::ImportSource;
use serde::{Deserialize, Deserializer};
use std::{collections::BTreeMap, ffi::OsString, io, time::Duration};

const LIMITS: Limits = Limits {
    timeout: Duration::from_secs(60),
    stdout: 4 * 1024 * 1024,
    stderr: 64 * 1024,
};
/// What is shown of an error the cloud's command printed.
const MAX_SAID_LINES: usize = 4;
const MAX_SAID_CHARS: usize = 400;
const MAX_TAG_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cloud {
    Aws,
    Gcloud,
    Azure,
}

impl Cloud {
    pub(super) const fn of(source: ImportSource) -> Option<Self> {
        match source {
            ImportSource::Aws => Some(Self::Aws),
            ImportSource::Gcloud => Some(Self::Gcloud),
            ImportSource::Azure => Some(Self::Azure),
            ImportSource::List => None,
        }
    }

    pub(super) const fn program(self) -> &'static str {
        match self {
            Self::Aws => "aws",
            Self::Gcloud => "gcloud",
            Self::Azure => "az",
        }
    }

    /// The tag its servers get.
    pub(super) const fn tag(self) -> &'static str {
        match self {
            Self::Aws => "aws",
            Self::Gcloud => "gcloud",
            Self::Azure => "azure",
        }
    }

    /// A request that lists and changes nothing. Only the fields that are read
    /// are asked for.
    const fn request(self) -> &'static [&'static str] {
        match self {
            Self::Aws => &[
                "ec2",
                "describe-instances",
                "--output",
                "json",
                "--query",
                "Reservations[].Instances[].{id:InstanceId,public:PublicIpAddress,ipv6:Ipv6Address,private:PrivateIpAddress,system:Platform,tags:Tags}",
            ],
            Self::Gcloud => &[
                "compute",
                "instances",
                "list",
                "--quiet",
                "--format",
                "json(id,name,labels,disks[].guestOsFeatures[].type,networkInterfaces[].networkIP,networkInterfaces[].accessConfigs[].natIP)",
            ],
            Self::Azure => &[
                "vm",
                "list",
                "--show-details",
                "--only-show-errors",
                "--output",
                "json",
                "--query",
                "[].{id:vmId,name:name,public:publicIps,private:privateIps,user:osProfile.adminUsername,system:storageProfile.osDisk.osType,tags:tags}",
            ],
        }
    }

    pub(super) fn arguments(self, options: &[OsString]) -> Vec<OsString> {
        self.request()
            .iter()
            .map(OsString::from)
            .chain(options.iter().cloned())
            .collect()
    }
}

pub(super) fn ask(
    cloud: Cloud,
    options: &[OsString],
    session: &ToolSession,
) -> Result<Vec<u8>, ImportError> {
    let program = cloud.program();
    let told = |error: io::Error| match error.kind() {
        io::ErrorKind::TimedOut => ImportError::CloudSilent(program),
        io::ErrorKind::FileTooLarge => ImportError::CloudTooMuch(program),
        _ => ImportError::CloudNotAsked(error.to_string()),
    };
    let command = session
        .interactive_command_with_environment(
            program,
            &cloud.arguments(options),
            // A pager would wait for a key that nobody can press.
            &[("AWS_PAGER", ""), ("NO_COLOR", "1")],
        )
        .map_err(told)?;
    let cancellation = Cancellation::install().map_err(told)?;
    let answer = capture(command, LIMITS, || cancellation.cancelled()).map_err(told)?;
    if !answer.status.success() {
        return Err(ImportError::CloudRefused {
            program,
            said: said(&answer.stderr),
        });
    }
    Ok(answer.stdout)
}

/// The start of an error message, without anything that could act on the
/// terminal.
fn said(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let text = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .take(MAX_SAID_LINES)
        .collect::<Vec<_>>()
        .join("\n  ");
    text.chars()
        .filter(|character| {
            *character == '\n' || !automexia_text::is_forbidden_in_shown_text(*character)
        })
        .take(MAX_SAID_CHARS)
        .collect()
}

/// One machine the way each cloud describes it. What is absent is null or left
/// out.
#[derive(Deserialize)]
struct Ec2 {
    id: String,
    public: Option<String>,
    ipv6: Option<String>,
    private: Option<String>,
    system: Option<String>,
    #[serde(default, deserialize_with = "null_is_empty")]
    tags: Vec<Ec2Tag>,
}

#[derive(Deserialize)]
struct Ec2Tag {
    #[serde(rename = "Key")]
    key: String,
    #[serde(rename = "Value", default)]
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gce {
    id: String,
    name: String,
    #[serde(default, deserialize_with = "null_is_empty")]
    labels: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "null_is_empty")]
    disks: Vec<GceDisk>,
    #[serde(default, deserialize_with = "null_is_empty")]
    network_interfaces: Vec<GceInterface>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GceDisk {
    #[serde(default, deserialize_with = "null_is_empty")]
    guest_os_features: Vec<GceFeature>,
}

#[derive(Deserialize)]
struct GceFeature {
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Deserialize)]
struct GceInterface {
    #[serde(rename = "networkIP")]
    private: Option<String>,
    #[serde(rename = "accessConfigs", default, deserialize_with = "null_is_empty")]
    access: Vec<GceAccess>,
}

#[derive(Deserialize)]
struct GceAccess {
    #[serde(rename = "natIP")]
    public: Option<String>,
}

#[derive(Deserialize)]
struct AzureVm {
    id: String,
    name: String,
    public: Option<String>,
    private: Option<String>,
    user: Option<String>,
    system: Option<String>,
    #[serde(default, deserialize_with = "null_is_empty")]
    tags: BTreeMap<String, String>,
}

fn null_is_empty<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// What every cloud comes down to.
struct Vm {
    id: String,
    name: Option<String>,
    public: Option<String>,
    private: Option<String>,
    user: Option<String>,
    windows: bool,
    environment: Option<String>,
}

impl From<Ec2> for Vm {
    fn from(vm: Ec2) -> Self {
        let name = vm
            .tags
            .iter()
            .find(|tag| tag.key == "Name")
            .map(|tag| tag.value.clone());
        Self {
            id: vm.id,
            name,
            public: first(vm.public).or_else(|| first(vm.ipv6)),
            private: first(vm.private),
            user: None,
            windows: is_windows(vm.system.as_deref()),
            environment: environment(
                vm.tags
                    .iter()
                    .map(|tag| (tag.key.as_str(), tag.value.as_str())),
            ),
        }
    }
}

impl From<Gce> for Vm {
    fn from(vm: Gce) -> Self {
        Self {
            id: vm.id,
            name: Some(vm.name),
            public: vm
                .network_interfaces
                .iter()
                .flat_map(|interface| &interface.access)
                .find_map(|access| first(access.public.clone())),
            private: vm
                .network_interfaces
                .iter()
                .find_map(|interface| first(interface.private.clone())),
            user: None,
            windows: vm
                .disks
                .iter()
                .flat_map(|disk| &disk.guest_os_features)
                .any(|feature| is_windows(Some(&feature.kind))),
            environment: environment(pairs(&vm.labels)),
        }
    }
}

impl From<AzureVm> for Vm {
    fn from(vm: AzureVm) -> Self {
        Self {
            id: vm.id,
            name: Some(vm.name),
            public: first(vm.public),
            private: first(vm.private),
            user: vm.user,
            windows: is_windows(vm.system.as_deref()),
            environment: environment(pairs(&vm.tags)),
        }
    }
}

fn pairs(map: &BTreeMap<String, String>) -> impl Iterator<Item = (&str, &str)> {
    map.iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
}

/// The first of some addresses. Azure writes them as one text with commas.
fn first(addresses: Option<String>) -> Option<String> {
    addresses?
        .split(',')
        .map(str::trim)
        .find(|address| !address.is_empty())
        .map(str::to_owned)
}

fn is_windows(system: Option<&str>) -> bool {
    system.is_some_and(|system| system.eq_ignore_ascii_case("windows"))
}

/// The tag that says what a machine is for. Production has one spelling here,
/// because that tag makes opening a server ask first.
fn environment<'a>(mut tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<String> {
    let value = tags
        .find(|(key, _)| {
            ["env", "environment", "stage"]
                .iter()
                .any(|known| key.eq_ignore_ascii_case(known))
        })?
        .1
        .trim()
        .to_lowercase();
    if ["prod", "production", "prd", "live"].contains(&value.as_str()) {
        return Some("production".to_owned());
    }
    (!value.is_empty()
        && value.len() <= MAX_TAG_BYTES
        && value
            .chars()
            .all(|character| character.is_alphanumeric() || "-_.".contains(character)))
    .then_some(value)
}

fn parse<T: Into<Vm> + for<'de> Deserialize<'de>>(
    answer: &[u8],
) -> serde_json::Result<Vec<Vm>> {
    Ok(serde_json::from_slice::<Vec<T>>(answer)?
        .into_iter()
        .map(Into::into)
        .collect())
}

/// The servers of an answer, by name.
pub(super) fn read(
    cloud: Cloud,
    answer: &[u8],
    private: bool,
) -> Result<Reading, ImportError> {
    let mut vms = match cloud {
        Cloud::Aws => parse::<Ec2>(answer),
        Cloud::Gcloud => parse::<Gce>(answer),
        Cloud::Azure => parse::<AzureVm>(answer),
    }
    .map_err(|_| ImportError::NotUnderstood(cloud.program()))?;
    vms.sort_by_cached_key(|vm| {
        (
            vm.name.as_ref().map(|name| name.to_lowercase()),
            vm.id.clone(),
        )
    });
    let mut reading = Reading::default();
    let (mut windows, mut without) = (0_usize, 0_usize);
    for vm in vms {
        if vm.windows {
            windows += 1;
            continue;
        }
        let Some(host) = (if private { vm.private } else { vm.public }) else {
            without += 1;
            continue;
        };
        reading.machines.push(Machine {
            name: vm.name.filter(|name| !name.trim().is_empty()),
            fallback_name: vm.id.clone(),
            key: vm.id,
            line: SshLine {
                host,
                user: None,
                port: None,
                jumps: Vec::new(),
                key_file: None,
                forwards: Vec::new(),
                left_out: Vec::new(),
            },
            usual_user: vm.user.filter(|user| !user.is_empty()),
            tags: std::iter::once(cloud.tag().to_owned())
                .chain(vm.environment)
                .collect(),
        });
    }
    if without > 0 {
        reading.notes.push(if private {
            format!("Left out: {without} without a private address.")
        } else {
            format!(
                "Left out: {without} without a public address. Add --private to use the private one."
            )
        });
    }
    if windows > 0 {
        reading
            .notes
            .push(format!("Left out: {windows} running Windows."));
    }
    Ok(reading)
}

#[cfg(test)]
mod tests;
