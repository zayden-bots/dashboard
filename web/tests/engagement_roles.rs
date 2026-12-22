use twilight_model::guild::Role;
use web::engagement::roles::role_facts;
use zayden_core::roles::{RoleFacts, RoleRefusal, ceiling, refusal};
use zayden_core::{ELEVATED_PERMISSIONS, StaffLevel};

const GUILD: u64 = 7;

fn role(
    id: u64,
    managed: bool,
    permissions: u64,
    position: i64,
) -> Result<Role, serde_json::Error> {
    serde_json::from_str(&format!(
        r#"{{"color":0,"colors":{{"primary_color":0}},"hoist":false,"id":"{id}","managed":{managed},"mentionable":false,"name":"r","permissions":"{permissions}","position":{position},"flags":0}}"#
    ))
}

fn facts(id: u64, position: i64) -> Result<RoleFacts, serde_json::Error> {
    role(id, false, 0, position).map(|role| role_facts(&role))
}

#[test]
fn a_discord_role_keeps_what_the_check_reads() {
    let bits = 1 << 11 | 1 << 28;
    let read = role_facts(&role(30, true, bits, 4).unwrap());

    assert_eq!(read, RoleFacts {
        id: 30,
        position: 4,
        managed: true,
        permissions: bits
    });
}

#[test]
fn positions_outside_the_range_are_clamped() {
    assert_eq!(facts(30, 70_000).unwrap().position, i16::MAX);
    assert_eq!(facts(30, -70_000).unwrap().position, i16::MIN);
}

#[test]
fn everyone_managed_and_elevated_roles_are_unsafe() {
    let refused = |id, managed, bits| {
        let role = role_facts(&role(id, managed, bits, 1).unwrap());
        refusal(GUILD, &role, i16::MAX, None)
    };

    assert_eq!(refused(30, false, 1 << 11), None);
    assert_eq!(refused(GUILD, false, 0), Some(RoleRefusal::Unsafe));
    assert_eq!(refused(30, true, 0), Some(RoleRefusal::Unsafe));
    for bits in [
        ELEVATED_PERMISSIONS.bits(),
        1 << 28,
        StaffLevel::Moderator.permission().bits(),
        StaffLevel::Manager.permission().bits(),
        StaffLevel::Admin.permission().bits(),
    ] {
        assert_eq!(refused(30, false, bits), Some(RoleRefusal::Unsafe), "{bits}");
    }
}

#[test]
fn a_role_must_sit_strictly_below_the_highest_held_role() {
    let roles = [facts(1, 5).unwrap(), facts(2, 9).unwrap(), facts(3, 2).unwrap()];
    let target = facts(4, 5).unwrap();

    assert_eq!(ceiling(&[1, 3], &roles), 5);
    assert_eq!(ceiling(&[], &roles), 0);
    assert_eq!(ceiling(&[8], &roles), 0);
    assert_eq!(refusal(GUILD, &target, 6, None), None);
    assert_eq!(refusal(GUILD, &target, 5, None), Some(RoleRefusal::AboveBot));
    assert_eq!(refusal(GUILD, &target, 9, Some(5)), Some(RoleRefusal::AboveMember));
    assert_eq!(refusal(GUILD, &target, 9, Some(6)), None);
}
