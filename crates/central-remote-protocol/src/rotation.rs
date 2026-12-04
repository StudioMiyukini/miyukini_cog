//! @id     central_remote_protocol_rotation
//! @do     definir_demande_rotation_cle_appareil
//! @role   protocol
//! @layer  core
//! @human  central-remote-protocol — format `MRA1` de la demande de rotation d'une clé d'appareil (message signé, transport).

//! Demande de rotation de la clé d'un appareil appairé (A-031), partagée par
//! le serveur (`central-remote`) et le client (`central-mobile`).
//!
//! # Message signé
//!
//! ```text
//! "miyukini/central-remote/rotation-appareil/v1" || 0x00 || cog_id (26, ASCII)
//!     || clé ancienne (32) || clé nouvelle (32) || pas_apres (u64 gros-boutiste, 8)
//! ```
//!
//! Le domaine est **propre à Central** : une demande interceptée (transport
//! HTTP du LAN) ne vaut ni liaison ni rotation `MLA2` auprès de MiyuCloud, et
//! inversement. L'ancienne clé est dans le message : la possession de la
//! nouvelle clé n'est prouvée que pour remplacer **cette** ancienne clé.
//!
//! # Transport (base64 URL sans remplissage), format `MRA1`
//!
//! | champ | octets |
//! |---|---|
//! | `"MRA1"` | 4 |
//! | clé nouvelle | 32 |
//! | `pas_apres` (BE) | 8 |
//! | signature du message par la clé nouvelle (**possession**) | 64 |
//! | clé ancienne | 32 |
//! | signature du message par la clé ancienne (**autorisation**) | 64 |
//!
//! Soit [`TAILLE_ROTATION`] = 204 octets. Ce crate ne signe ni ne vérifie
//! (aucune dépendance cryptographique) : il fixe les octets.

/// En-tête du format de transport.
pub const MAGIC_ROTATION: [u8; 4] = *b"MRA1";
/// Séparation de domaine du message signé.
pub const DOMAINE_ROTATION: &[u8] = b"miyukini/central-remote/rotation-appareil/v1";
/// Longueur d'un `cog_id` (base32, ASCII).
pub const TAILLE_COG_ID: usize = 26;
/// Longueur d'une demande de rotation.
pub const TAILLE_ROTATION: usize = 4 + 32 + 8 + 64 + 32 + 64;
/// Longueur maximale du texte base64 URL d'une demande.
pub const TAILLE_MAX_TEXTE: usize = TAILLE_ROTATION.div_ceil(3) * 4;

/// Octets signés par les deux clés ; `None` si `cog_id` n'a pas la forme
/// attendue (26 caractères ASCII).
pub fn message_rotation(cog_id: &str, ancienne: &[u8; 32], nouvelle: &[u8; 32], pas_apres: u64) -> Option<Vec<u8>> {
    if cog_id.len() != TAILLE_COG_ID || !cog_id.is_ascii() {
        return None;
    }
    let mut m = Vec::with_capacity(DOMAINE_ROTATION.len() + 1 + TAILLE_COG_ID + 32 + 32 + 8);
    m.extend_from_slice(DOMAINE_ROTATION);
    m.push(0);
    m.extend_from_slice(cog_id.as_bytes());
    m.extend_from_slice(ancienne);
    m.extend_from_slice(nouvelle);
    m.extend_from_slice(&pas_apres.to_be_bytes());
    Some(m)
}

/// Octets de transport d'une demande (à encoder en base64 URL).
pub fn octets_rotation(
    nouvelle: &[u8; 32],
    pas_apres: u64,
    preuve: &[u8; 64],
    ancienne: &[u8; 32],
    autorisation: &[u8; 64],
) -> Vec<u8> {
    let mut o = Vec::with_capacity(TAILLE_ROTATION);
    o.extend_from_slice(&MAGIC_ROTATION);
    o.extend_from_slice(nouvelle);
    o.extend_from_slice(&pas_apres.to_be_bytes());
    o.extend_from_slice(preuve);
    o.extend_from_slice(ancienne);
    o.extend_from_slice(autorisation);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    const COG: &str = "abcdefghijklmnopqrstuvwxyz";

    #[test]
    fn message_layout_is_fixed() {
        let m = message_rotation(COG, &[1; 32], &[2; 32], 0x0102_0304_0506_0708).unwrap();
        let d = DOMAINE_ROTATION.len();
        assert_eq!(m.len(), d + 1 + 26 + 32 + 32 + 8);
        assert_eq!(&m[..d], DOMAINE_ROTATION);
        assert_eq!(m[d], 0);
        assert_eq!(&m[d + 1..d + 27], COG.as_bytes());
        assert_eq!(&m[d + 27..d + 59], &[1; 32]);
        assert_eq!(&m[d + 59..d + 91], &[2; 32]);
        assert_eq!(&m[d + 91..], &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn message_binds_every_field() {
        let base = message_rotation(COG, &[1; 32], &[2; 32], 9).unwrap();
        assert_ne!(base, message_rotation("zbcdefghijklmnopqrstuvwxyz", &[1; 32], &[2; 32], 9).unwrap());
        assert_ne!(base, message_rotation(COG, &[3; 32], &[2; 32], 9).unwrap());
        assert_ne!(base, message_rotation(COG, &[1; 32], &[3; 32], 9).unwrap());
        assert_ne!(base, message_rotation(COG, &[1; 32], &[2; 32], 10).unwrap());
        // Ancienne et nouvelle ne sont pas interchangeables.
        assert_ne!(base, message_rotation(COG, &[2; 32], &[1; 32], 9).unwrap());
    }

    #[test]
    fn malformed_cog_id_gives_no_message() {
        assert!(message_rotation("", &[1; 32], &[2; 32], 9).is_none());
        assert!(message_rotation(&COG[..25], &[1; 32], &[2; 32], 9).is_none());
        assert!(message_rotation("abcdefghijklmnopqrstuvwxyzz", &[1; 32], &[2; 32], 9).is_none());
        assert!(message_rotation("àbcdefghijklmnopqrstuvwxy", &[1; 32], &[2; 32], 9).is_none());
    }

    #[test]
    fn transport_layout_is_fixed() {
        let o = octets_rotation(&[1; 32], 7, &[2; 64], &[3; 32], &[4; 64]);
        assert_eq!(o.len(), TAILLE_ROTATION);
        assert_eq!(&o[..4], b"MRA1");
        assert_eq!(&o[4..36], &[1; 32]);
        assert_eq!(&o[36..44], &7u64.to_be_bytes());
        assert_eq!(&o[44..108], &[2; 64]);
        assert_eq!(&o[108..140], &[3; 32]);
        assert_eq!(&o[140..], &[4; 64]);
        assert_eq!(TAILLE_MAX_TEXTE, 272);
    }
}
