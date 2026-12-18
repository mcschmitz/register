use super::*;

const GET_GROUP: &str = r#"<GetGroupResponse xmlns="https://iam.amazonaws.com/doc/2010-05-08/">
  <GetGroupResult>
    <Group>
      <Path>/register-k3x9q2mzab/</Path>
      <GroupName>register-k3x9q2mzab-members</GroupName>
      <GroupId>AGPACKCEVSQ6C2EXAMPLE</GroupId>
      <Arn>arn:aws:iam::111122223333:group/register-k3x9q2mzab/register-k3x9q2mzab-members</Arn>
    </Group>
    <Users>
      <member>
        <Path>/register-k3x9q2mzab/members/</Path>
        <UserName>m-01jf0000000000000000000001</UserName>
        <UserId>AIDACKCEVSQ6C2EXAMPLE</UserId>
        <Arn>arn:aws:iam::111122223333:user/register-k3x9q2mzab/members/m-01jf0000000000000000000001</Arn>
        <CreateDate>2026-12-15T10:04:21Z</CreateDate>
      </member>
      <member>
        <Path>/register-k3x9q2mzab/members/</Path>
        <UserName>m-01jf0000000000000000000002</UserName>
        <UserId>AIDACKCEVSQ6C2EXAMPLF</UserId>
        <Arn>arn:aws:iam::111122223333:user/register-k3x9q2mzab/members/m-01jf0000000000000000000002</Arn>
      </member>
    </Users>
    <IsTruncated>true</IsTruncated>
    <Marker>next-page</Marker>
  </GetGroupResult>
  <ResponseMetadata>
    <RequestId>7a62c49f-347e-4fc4-9331-6e8eEXAMPLE</RequestId>
  </ResponseMetadata>
</GetGroupResponse>"#;

#[test]
fn a_group_page_gives_its_users_and_the_marker_of_the_next_page() {
    let page: GroupPage = result("GetGroup", GET_GROUP.as_bytes()).unwrap();

    let (users, next) = page.into_parts();

    let names: Vec<(&str, &str)> = (users.iter())
        .map(|u| (u.name.as_str(), u.path.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            (
                "m-01jf0000000000000000000001",
                "/register-k3x9q2mzab/members/"
            ),
            (
                "m-01jf0000000000000000000002",
                "/register-k3x9q2mzab/members/"
            ),
        ]
    );
    assert_eq!(next.as_deref(), Some("next-page"));
    let created: Vec<Option<&str>> = users.iter().map(|u| u.created.as_deref()).collect();
    assert_eq!(created, [Some("2026-12-15T10:04:21Z"), None]);
    assert!(Timestamp::parse("2026-12-15T10:04:21Z").is_some());
}

#[test]
fn an_empty_last_page_has_no_users_and_no_next_page() {
    let xml = r#"<ListAccessKeysResponse xmlns="https://iam.amazonaws.com/doc/2010-05-08/">
      <ListAccessKeysResult><AccessKeyMetadata/><IsTruncated>false</IsTruncated></ListAccessKeysResult>
    </ListAccessKeysResponse>"#;

    let page: KeysPage = result("ListAccessKeys", xml.as_bytes()).unwrap();

    let (keys, next) = page.into_parts();
    assert!(keys.is_empty());
    assert_eq!(next, None);
}

#[test]
fn a_new_access_key_answer_gives_its_id_and_secret() {
    let xml = r#"<CreateAccessKeyResponse xmlns="https://iam.amazonaws.com/doc/2010-05-08/">
      <CreateAccessKeyResult>
        <AccessKey>
          <UserName>m-01jf0000000000000000000001</UserName>
          <AccessKeyId>AKIAIOSFODNN7EXAMPLE</AccessKeyId>
          <Status>Active</Status>
          <SecretAccessKey>wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY</SecretAccessKey>
        </AccessKey>
      </CreateAccessKeyResult>
    </CreateAccessKeyResponse>"#;

    let created: NewKey = result("CreateAccessKey", xml.as_bytes()).unwrap();

    assert_eq!(created.key.id, "AKIAIOSFODNN7EXAMPLE");
    assert_eq!(
        created.key.secret,
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"
    );
}

#[test]
fn errors_keep_only_their_code() {
    let iam = br#"<ErrorResponse xmlns="https://iam.amazonaws.com/doc/2010-05-08/">
      <Error><Type>Sender</Type><Code>NoSuchEntity</Code>
      <Message>The user with name m-x cannot be found.</Message></Error>
      <RequestId>1</RequestId></ErrorResponse>"#;
    let s3 = br#"<Error><Code>NoSuchLifecycleConfiguration</Code>
      <Message>The lifecycle configuration does not exist</Message></Error>"#;
    let denied = br#"<ErrorResponse><Error><Code>AccessDenied</Code>
      <Message>User: arn:aws:iam::111122223333:user/x is not authorized</Message></Error></ErrorResponse>"#;
    let other = br#"<ErrorResponse><Error><Code>Throttling</Code>
      <Message>Rate exceeded for account 111122223333</Message></Error></ErrorResponse>"#;

    assert!(matches!(
        error(StatusCode::NOT_FOUND, iam),
        ApiError::NotFound
    ));
    assert!(matches!(
        error(StatusCode::NOT_FOUND, s3),
        ApiError::NotFound
    ));
    assert!(matches!(
        error(StatusCode::FORBIDDEN, denied),
        ApiError::Denied
    ));
    let failed = error(StatusCode::BAD_REQUEST, other);
    assert!(matches!(&failed, ApiError::Failed { code, .. } if code == "Throttling"));
    assert!(!failed.to_string().contains("111122223333"));
}

#[test]
fn bucket_settings_are_read_from_the_settings_answers() {
    let versioning: Versioning = parse(
        br#"<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
          <Status>Enabled</Status></VersioningConfiguration>"#,
    )
    .unwrap();
    let block: PublicAccessBlock = parse(
        br#"<PublicAccessBlockConfiguration><BlockPublicAcls>true</BlockPublicAcls>
          <IgnorePublicAcls>true</IgnorePublicAcls><BlockPublicPolicy>true</BlockPublicPolicy>
          <RestrictPublicBuckets>true</RestrictPublicBuckets></PublicAccessBlockConfiguration>"#,
    )
    .unwrap();
    let ownership: OwnershipControls = parse(
        br#"<OwnershipControls><Rule><ObjectOwnership>BucketOwnerEnforced</ObjectOwnership></Rule>
          </OwnershipControls>"#,
    )
    .unwrap();
    let lifecycle: Lifecycle = parse(
        br#"<LifecycleConfiguration><Rule><ID>register</ID><Filter/><Status>Enabled</Status>
          <NoncurrentVersionExpiration><NoncurrentDays>7</NoncurrentDays></NoncurrentVersionExpiration>
          <AbortIncompleteMultipartUpload><DaysAfterInitiation>7</DaysAfterInitiation>
          </AbortIncompleteMultipartUpload></Rule></LifecycleConfiguration>"#,
    )
    .unwrap();

    assert_eq!(
        settings(&versioning, &block, &ownership, &lifecycle),
        BucketSettings {
            versioning: true,
            public_access_blocked: true,
            owner_enforced: true,
            aborts_incomplete_uploads: true,
        }
    );
    assert_eq!(
        settings(
            &Versioning::default(),
            &PublicAccessBlock::default(),
            &OwnershipControls::default(),
            &Lifecycle::default()
        ),
        BucketSettings::default()
    );
}

#[test]
fn the_simulator_allows_only_what_it_answered_as_allowed() {
    let actions = ["iam:TagUser", "iam:DeleteUser"];
    let answer = |second: &str, verdict: &str, truncated: bool| {
        let xml = format!(
            "<SimulatePrincipalPolicyResponse><SimulatePrincipalPolicyResult><EvaluationResults>
             <member><EvalActionName>iam:DeleteUser</EvalActionName>
             <EvalDecision>allowed</EvalDecision></member>
             <member><EvalActionName>{second}</EvalActionName>
             <EvalDecision>{verdict}</EvalDecision></member>
             </EvaluationResults><IsTruncated>{truncated}</IsTruncated>
             </SimulatePrincipalPolicyResult></SimulatePrincipalPolicyResponse>"
        );
        let simulation = result("SimulatePrincipalPolicy", xml.as_bytes()).unwrap();
        decision(&actions, &simulation)
    };

    assert_eq!(answer("iam:TagUser", "allowed", false), Decision::Allowed);
    assert_eq!(
        answer("iam:TagUser", "implicitDeny", false),
        Decision::Denied
    );
    assert_eq!(answer("iam:DeleteUser", "allowed", false), Decision::Denied);
    assert_eq!(answer("iam:TagUser", "allowed", true), Decision::Denied);
}

#[test]
fn creating_a_user_sends_the_members_path_boundary_and_numbered_tags() {
    let user = NewUser {
        name: "m-alex",
        path: "/register-x/members/",
        boundary: "arn:aws:iam::111122223333:policy/register-x/register-x-member-files",
        tags: &[("register-name", "QWxleA"), ("team", "Mix + Edit")],
    };
    let body = create_user_form(&user);
    let request = Url::parse(&format!("https://example.invalid/?{body}")).unwrap();
    let fields: std::collections::HashMap<_, _> = request.query_pairs().collect();
    assert_eq!(fields["Action"], "CreateUser");
    assert_eq!(fields["Version"], IAM_VERSION);
    assert_eq!(fields["UserName"], user.name);
    assert_eq!(fields["Path"], user.path);
    assert_eq!(fields["PermissionsBoundary"], user.boundary);
    assert_eq!(fields["Tags.member.1.Key"], "register-name");
    assert_eq!(fields["Tags.member.1.Value"], "QWxleA");
    assert_eq!(fields["Tags.member.2.Key"], "team");
    assert_eq!(fields["Tags.member.2.Value"], "Mix + Edit");
}
