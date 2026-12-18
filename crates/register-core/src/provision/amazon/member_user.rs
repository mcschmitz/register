use super::MemberId;

pub(super) const MEMBER_USER_PREFIX: &str = "m-";

pub(super) fn user_name(member: MemberId) -> String {
    format!(
        "{MEMBER_USER_PREFIX}{}",
        member.0.to_string().to_ascii_lowercase()
    )
}
