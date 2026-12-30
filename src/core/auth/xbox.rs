/// The numbers are the `XO_E_*` codes of `xsapi_utils.cpp` in microsoft/xbox-live-api.
pub(super) fn refusal(code: u64) -> Option<&'static str> {
    Some(match code {
        0x8015_DC03 => {
            "Xbox has banned this account; see https://enforcement.xbox.com for the reason"
        }
        0x8015_DC05 => {
            "parental controls keep this account from playing online; an adult of the family can \
             allow it at https://account.microsoft.com/family"
        }
        0x8015_DC09 => {
            "this Microsoft account has no Xbox profile; create one at https://www.xbox.com and \
             sign in again"
        }
        0x8015_DC0A => {
            "this account has not accepted the terms of Xbox; accept them at https://www.xbox.com \
             and sign in again"
        }
        0x8015_DC0B => "Xbox is not available in the country or region of this account",
        0x8015_DC0C => {
            "Xbox needs a proof of age for this account; sign in at https://www.xbox.com and \
             follow what it asks"
        }
        0x8015_DC0D => {
            "the play time that the family allows this account is over; try later or change the \
             limit at https://account.microsoft.com/family"
        }
        0x8015_DC0E => {
            "this is a child account outside of a family; an adult has to add it at \
             https://account.microsoft.com/family"
        }
        _ => return None,
    })
}
