use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use object_store::aws::{AwsAuthorizer, AwsCredential};
use object_store::client::{HttpRequest, HttpRequestBody};
use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::api::{AmazonApi, ApiError, BucketSettings, Caller, Decision, NewUser, User};
use crate::provision::ProvisionError;
use crate::store::Secret;
use crate::timestamp::Timestamp;

/// IAM has one endpoint for every region, signed as `us-east-1`.
const IAM: &str = "https://iam.amazonaws.com/";
const IAM_REGION: &str = "us-east-1";
const IAM_VERSION: &str = "2010-05-08";
const STS_VERSION: &str = "2011-06-15";
const PAGE_SIZE: &str = "1000";
const TIMEOUT: Duration = Duration::from_secs(60);

/// [`AmazonApi`] over Amazon's query and S3 APIs, signed with the owner device's key the way
/// `object_store` signs its own requests.
pub struct HttpAmazonApi {
    client: reqwest::Client,
    credential: AwsCredential,
    region: String,
}

impl fmt::Debug for HttpAmazonApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpAmazonApi")
    }
}

impl HttpAmazonApi {
    /// `region` is the bucket's, a plain host label (see the setup code's checks).
    pub fn new(region: &str, access_key_id: &str, secret: &Secret) -> Result<Self, ProvisionError> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| ProvisionError::Unreachable(Box::new(e)))?;
        Ok(Self {
            client,
            credential: AwsCredential {
                key_id: access_key_id.to_owned(),
                secret_key: secret.expose().to_owned(),
                token: None,
            },
            region: region.to_owned(),
        })
    }

    async fn send(
        &self,
        method: Method,
        url: Url,
        (service, region): (&str, &str),
        form: Option<String>,
    ) -> Result<Vec<u8>, ApiError> {
        let body = form.clone().unwrap_or_default();
        let mut request = HttpRequest::new(HttpRequestBody::from(body.clone()));
        *request.method_mut() = method.clone();
        *request.uri_mut() = url.as_str().parse().map_err(|_| unsigned())?;
        if form.is_some() {
            request.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/x-www-form-urlencoded; charset=utf-8"),
            );
        }
        AwsAuthorizer::new(&self.credential, service, region)
            .try_authorize(&mut request, None)
            .map_err(|_| unsigned())?;
        let response = self
            .client
            .request(method, url)
            .headers(request.headers().clone())
            .body(body)
            .send()
            .await
            .map_err(|e| ApiError::Unreachable(Box::new(e)))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| ApiError::Unreachable(Box::new(e)))?;
        if status.is_success() {
            Ok(bytes.to_vec())
        } else {
            Err(error(status, &bytes))
        }
    }

    async fn iam(&self, action: &str, params: &[(&str, &str)]) -> Result<Vec<u8>, ApiError> {
        self.iam_form(form(action, IAM_VERSION, params)).await
    }

    async fn iam_form(&self, form: String) -> Result<Vec<u8>, ApiError> {
        let url = Url::parse(IAM).expect("the IAM endpoint is a valid URL");
        (self.send(Method::POST, url, ("iam", IAM_REGION), Some(form))).await
    }

    /// The `<action>Result` element of an IAM answer.
    async fn iam_result<T: DeserializeOwned>(
        &self,
        action: &str,
        params: &[(&str, &str)],
    ) -> Result<T, ApiError> {
        let bytes = self.iam(action, params).await?;
        result(action, &bytes)
    }

    /// Every item of a list IAM answers in pages, following its marker.
    async fn iam_list<P: DeserializeOwned + Paged>(
        &self,
        action: &str,
        params: &[(&str, &str)],
    ) -> Result<Vec<P::Item>, ApiError> {
        let mut items = Vec::new();
        let mut marker = String::new();
        loop {
            let mut paged = params.to_vec();
            paged.push(("MaxItems", PAGE_SIZE));
            if !marker.is_empty() {
                paged.push(("Marker", &marker));
            }
            let page: P = self.iam_result(action, &paged).await?;
            let (mut page_items, next) = page.into_parts();
            items.append(&mut page_items);
            match next {
                Some(next) if !next.is_empty() => marker = next,
                _ => return Ok(items),
            }
        }
    }

    /// A bucket setting read with `query`; one the bucket does not have reads as not set.
    async fn s3_setting<T: DeserializeOwned + Default>(
        &self,
        bucket: &str,
        query: &str,
    ) -> Result<T, ApiError> {
        let url = Url::parse(&format!(
            "https://{bucket}.s3.{}.amazonaws.com/?{query}",
            self.region
        ))
        .map_err(|_| unsigned())?;
        match self
            .send(Method::GET, url, ("s3", &self.region), None)
            .await
        {
            Ok(bytes) => parse(&bytes),
            Err(ApiError::NotFound) => Ok(T::default()),
            Err(e) => Err(e),
        }
    }
}

fn unsigned() -> ApiError {
    ApiError::Failed {
        status: 0,
        code: "the request could not be signed".into(),
    }
}

fn unreadable() -> ApiError {
    ApiError::Failed {
        status: 200,
        code: "the answer could not be read".into(),
    }
}

fn form(action: &str, version: &str, params: &[(&str, &str)]) -> String {
    let mut url = Url::parse("https://form.invalid/").expect("a valid URL");
    url.query_pairs_mut()
        .append_pair("Action", action)
        .append_pair("Version", version)
        .extend_pairs(params);
    url.query().unwrap_or_default().to_owned()
}

fn create_user_form(user: &NewUser<'_>) -> String {
    let tags: Vec<_> = user
        .tags
        .iter()
        .enumerate()
        .flat_map(|(index, (key, value))| {
            [
                (format!("Tags.member.{}.Key", index + 1), *key),
                (format!("Tags.member.{}.Value", index + 1), *value),
            ]
        })
        .collect();
    let mut params = vec![
        ("UserName", user.name),
        ("Path", user.path),
        ("PermissionsBoundary", user.boundary),
    ];
    params.extend(tags.iter().map(|(field, value)| (field.as_str(), *value)));
    form("CreateUser", IAM_VERSION, &params)
}

/// The markup inside the first element called `name`, at any depth, as it stands.
fn element(xml: &[u8], name: &str) -> Option<String> {
    let text = std::str::from_utf8(xml).ok()?;
    let mut reader = Reader::from_str(text);
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) if start.local_name().as_ref() == name => {
                let end = start.to_end().into_owned();
                let inner = reader.read_text(end.name()).ok()?;
                return Some(inner.into_inner().into_owned());
            }
            Event::Empty(empty) if empty.local_name().as_ref() == name => {
                return Some(String::new());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn result<T: DeserializeOwned>(action: &str, xml: &[u8]) -> Result<T, ApiError> {
    let inner = element(xml, &format!("{action}Result")).ok_or_else(unreadable)?;
    parse(format!("<r>{inner}</r>").as_bytes())
}

fn parse<T: DeserializeOwned>(xml: &[u8]) -> Result<T, ApiError> {
    let text = std::str::from_utf8(xml).map_err(|_| unreadable())?;
    // No detail from the parser: an access key answer holds the secret.
    quick_xml::de::from_str(text).map_err(|_| unreadable())
}

/// Only the error's code is kept: Amazon's messages name the account.
fn error(status: StatusCode, body: &[u8]) -> ApiError {
    let code = element(body, "Code").unwrap_or_default();
    match code.as_str() {
        "NoSuchEntity"
        | "NoSuchLifecycleConfiguration"
        | "NoSuchPublicAccessBlockConfiguration"
        | "OwnershipControlsNotFoundError" => ApiError::NotFound,
        "EntityAlreadyExists" => ApiError::Exists,
        "DeleteConflict" => ApiError::Conflict,
        "AccessDenied"
        | "InvalidClientTokenId"
        | "InvalidAccessKeyId"
        | "SignatureDoesNotMatch"
        | "ExpiredToken" => ApiError::Denied,
        _ if status == StatusCode::FORBIDDEN => ApiError::Denied,
        _ => ApiError::Failed {
            status: status.as_u16(),
            code,
        },
    }
}

trait Paged {
    type Item;
    /// The page's items and the marker of the next page, if there is one.
    fn into_parts(self) -> (Vec<Self::Item>, Option<String>);
}

#[derive(Deserialize)]
struct List<T> {
    #[serde(rename = "member", default = "Vec::new")]
    items: Vec<T>,
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

fn next(truncated: bool, marker: Option<String>) -> Option<String> {
    marker.filter(|_| truncated)
}

#[derive(Deserialize)]
struct GroupPage {
    #[serde(rename = "Users", default)]
    users: List<UserEntry>,
    #[serde(rename = "IsTruncated", default)]
    truncated: bool,
    #[serde(rename = "Marker")]
    marker: Option<String>,
}

impl Paged for GroupPage {
    type Item = UserEntry;
    fn into_parts(self) -> (Vec<UserEntry>, Option<String>) {
        (self.users.items, next(self.truncated, self.marker))
    }
}

#[derive(Deserialize)]
struct UserEntry {
    #[serde(rename = "UserName")]
    name: String,
    #[serde(rename = "Path", default)]
    path: String,
    #[serde(rename = "CreateDate")]
    created: Option<String>,
}

#[derive(Deserialize)]
struct TagsPage {
    #[serde(rename = "Tags", default)]
    tags: List<Tag>,
    #[serde(rename = "IsTruncated", default)]
    truncated: bool,
    #[serde(rename = "Marker")]
    marker: Option<String>,
}

impl Paged for TagsPage {
    type Item = Tag;
    fn into_parts(self) -> (Vec<Tag>, Option<String>) {
        (self.tags.items, next(self.truncated, self.marker))
    }
}

#[derive(Deserialize)]
struct Tag {
    #[serde(rename = "Key")]
    key: String,
    #[serde(rename = "Value", default)]
    value: String,
}

#[derive(Deserialize)]
struct KeysPage {
    #[serde(rename = "AccessKeyMetadata", default)]
    keys: List<KeyEntry>,
    #[serde(rename = "IsTruncated", default)]
    truncated: bool,
    #[serde(rename = "Marker")]
    marker: Option<String>,
}

impl Paged for KeysPage {
    type Item = KeyEntry;
    fn into_parts(self) -> (Vec<KeyEntry>, Option<String>) {
        (self.keys.items, next(self.truncated, self.marker))
    }
}

#[derive(Deserialize)]
struct KeyEntry {
    #[serde(rename = "AccessKeyId")]
    id: String,
}

#[derive(Deserialize)]
struct NewKey {
    #[serde(rename = "AccessKey")]
    key: NewKeyDetail,
}

#[derive(Deserialize)]
struct NewKeyDetail {
    #[serde(rename = "AccessKeyId")]
    id: String,
    #[serde(rename = "SecretAccessKey")]
    secret: String,
}

#[derive(Deserialize)]
struct Simulation {
    #[serde(rename = "IsTruncated", default)]
    truncated: bool,
    #[serde(rename = "EvaluationResults", default)]
    results: List<Evaluation>,
}

#[derive(Deserialize)]
struct Evaluation {
    #[serde(rename = "EvalActionName", default)]
    action: String,
    #[serde(rename = "EvalDecision")]
    decision: String,
}

#[derive(Deserialize)]
struct CallerIdentity {
    #[serde(rename = "Account")]
    account: String,
    #[serde(rename = "Arn")]
    arn: String,
}

#[derive(Default, Deserialize)]
struct Versioning {
    #[serde(rename = "Status", default)]
    status: String,
}

#[derive(Default, Deserialize)]
struct PublicAccessBlock {
    #[serde(rename = "BlockPublicAcls", default)]
    block_public_acls: bool,
    #[serde(rename = "IgnorePublicAcls", default)]
    ignore_public_acls: bool,
    #[serde(rename = "BlockPublicPolicy", default)]
    block_public_policy: bool,
    #[serde(rename = "RestrictPublicBuckets", default)]
    restrict_public_buckets: bool,
}

#[derive(Default, Deserialize)]
struct OwnershipControls {
    #[serde(rename = "Rule", default)]
    rules: Vec<OwnershipRule>,
}

#[derive(Deserialize)]
struct OwnershipRule {
    #[serde(rename = "ObjectOwnership", default)]
    object_ownership: String,
}

#[derive(Default, Deserialize)]
struct Lifecycle {
    #[serde(rename = "Rule", default)]
    rules: Vec<LifecycleRule>,
}

#[derive(Deserialize)]
struct LifecycleRule {
    #[serde(rename = "Status", default)]
    status: String,
    #[serde(rename = "AbortIncompleteMultipartUpload")]
    abort_incomplete: Option<AbortIncomplete>,
}

#[derive(Deserialize)]
struct AbortIncomplete {
    #[serde(rename = "DaysAfterInitiation", default)]
    days: u32,
}

fn settings(
    versioning: &Versioning,
    block: &PublicAccessBlock,
    ownership: &OwnershipControls,
    lifecycle: &Lifecycle,
) -> BucketSettings {
    BucketSettings {
        versioning: versioning.status == "Enabled",
        public_access_blocked: block.block_public_acls
            && block.ignore_public_acls
            && block.block_public_policy
            && block.restrict_public_buckets,
        owner_enforced: (ownership.rules.iter())
            .any(|rule| rule.object_ownership == "BucketOwnerEnforced"),
        aborts_incomplete_uploads: (lifecycle.rules.iter()).any(|rule| {
            rule.status == "Enabled" && rule.abort_incomplete.as_ref().is_some_and(|a| a.days > 0)
        }),
    }
}

#[async_trait]
impl AmazonApi for HttpAmazonApi {
    async fn caller(&self) -> Result<Caller, ApiError> {
        let url = Url::parse(&format!("https://sts.{}.amazonaws.com/", self.region))
            .map_err(|_| unsigned())?;
        let form = form("GetCallerIdentity", STS_VERSION, &[]);
        let bytes = (self.send(Method::POST, url, ("sts", &self.region), Some(form))).await?;
        let identity: CallerIdentity = result("GetCallerIdentity", &bytes)?;
        Ok(Caller {
            account: identity.account,
            arn: identity.arn,
        })
    }

    async fn bucket(&self, bucket: &str) -> Result<BucketSettings, ApiError> {
        let versioning: Versioning = self.s3_setting(bucket, "versioning").await?;
        let block: PublicAccessBlock = self.s3_setting(bucket, "publicAccessBlock").await?;
        let ownership: OwnershipControls = self.s3_setting(bucket, "ownershipControls").await?;
        let lifecycle: Lifecycle = self.s3_setting(bucket, "lifecycle").await?;
        Ok(settings(&versioning, &block, &ownership, &lifecycle))
    }

    async fn simulate(
        &self,
        principal: &str,
        actions: &[&str],
        resource: &str,
        boundary: Option<&str>,
    ) -> Result<Decision, ApiError> {
        let fields: Vec<_> = (1..=actions.len())
            .map(|i| format!("ActionNames.member.{i}"))
            .collect();
        let mut params = vec![
            ("PolicySourceArn", principal),
            ("ResourceArns.member.1", resource),
        ];
        params.extend(
            fields
                .iter()
                .map(String::as_str)
                .zip(actions.iter().copied()),
        );
        if let Some(boundary) = boundary {
            params.extend([
                (
                    "ContextEntries.member.1.ContextKeyName",
                    "iam:PermissionsBoundary",
                ),
                ("ContextEntries.member.1.ContextKeyType", "string"),
                (
                    "ContextEntries.member.1.ContextKeyValues.member.1",
                    boundary,
                ),
            ]);
        }
        let simulation: Simulation = self.iam_result("SimulatePrincipalPolicy", &params).await?;
        Ok(decision(actions, &simulation))
    }

    async fn create_user(&self, user: &NewUser<'_>) -> Result<(), ApiError> {
        self.iam_form(create_user_form(user)).await.map(drop)
    }

    async fn add_user_to_group(&self, group: &str, user: &str) -> Result<(), ApiError> {
        let params = [("GroupName", group), ("UserName", user)];
        self.iam("AddUserToGroup", &params).await.map(drop)
    }

    async fn remove_user_from_group(&self, group: &str, user: &str) -> Result<(), ApiError> {
        let params = [("GroupName", group), ("UserName", user)];
        self.iam("RemoveUserFromGroup", &params).await.map(drop)
    }

    async fn group_users(&self, group: &str) -> Result<Vec<User>, ApiError> {
        let users = (self.iam_list::<GroupPage>("GetGroup", &[("GroupName", group)])).await?;
        Ok(users
            .into_iter()
            .map(|user| User {
                name: user.name,
                path: user.path,
                created: user.created.as_deref().and_then(Timestamp::parse),
            })
            .collect())
    }

    async fn user_tags(&self, user: &str) -> Result<Vec<(String, String)>, ApiError> {
        let tags = (self.iam_list::<TagsPage>("ListUserTags", &[("UserName", user)])).await?;
        Ok(tags.into_iter().map(|tag| (tag.key, tag.value)).collect())
    }

    async fn create_access_key(&self, user: &str) -> Result<(String, Secret), ApiError> {
        let created: NewKey = self
            .iam_result("CreateAccessKey", &[("UserName", user)])
            .await?;
        Ok((created.key.id, Secret::new(created.key.secret)))
    }

    async fn access_keys(&self, user: &str) -> Result<Vec<String>, ApiError> {
        let keys = (self.iam_list::<KeysPage>("ListAccessKeys", &[("UserName", user)])).await?;
        Ok(keys.into_iter().map(|key| key.id).collect())
    }

    async fn delete_access_key(&self, user: &str, key_id: &str) -> Result<(), ApiError> {
        let params = [("UserName", user), ("AccessKeyId", key_id)];
        self.iam("DeleteAccessKey", &params).await.map(drop)
    }

    async fn delete_user(&self, user: &str) -> Result<(), ApiError> {
        self.iam("DeleteUser", &[("UserName", user)])
            .await
            .map(drop)
    }
}

fn decision(actions: &[&str], simulation: &Simulation) -> Decision {
    let results = &simulation.results.items;
    if !simulation.truncated
        && !actions.is_empty()
        && results.len() == actions.len()
        && actions.iter().all(|action| {
            results
                .iter()
                .any(|e| e.action.eq_ignore_ascii_case(action) && e.decision == "allowed")
        })
    {
        Decision::Allowed
    } else {
        Decision::Denied
    }
}

#[cfg(test)]
mod tests;
