//! @id     central_remote_rotation
//! @do     verifier_rotation_cle_appareil
//! @role   security
//! @layer  toolkit
//! @human  central-remote — demande `MRA1` de rotation : la nouvelle clé d'appareil prouve sa possession, l'ancienne l'autorise.

//! Rotation signée de la clé d'un appareil appairé (A-031, lève la limite
//! d'A-030 : plus de ré-appairage quand l'ancienne clé est encore lisible).
//!
//! Format et message signé : [`central_remote_protocol::rotation`] (`MRA1`,
//! 204 octets, domaine propre à Central, ancienne clé liée dans le message).
//! Ce n'est **pas** le `MLA2` de MiyuCloud : la demande voyage en HTTP sur le
//! LAN, et une preuve de possession `MLA2` interceptée y vaudrait liaison
//! auprès de MiyuCloud pendant sa validité. Un `MLA2` est refusé ici.
//!
//! Il n'existe pas de forme « possession seule » : Central n'a pas de session
//! de confiance qui la porterait ; sans ancienne clé, l'appareil refait un
//! appairage (code comparé par l'utilisateur).
//!
//! Refus : échéance passée ou à plus de 5 min (+ tolérance d'horloge), clé
//! faible, signature invalide (`verify_strict`), clé ancienne égale à la
//! nouvelle, autre longueur ou autre en-tête. L'appartenance de la clé
//! ancienne à la liste blanche et l'authentification de la requête (signée par
//! l'ancienne clé) sont à la charge de l'appelant
//! ([`crate::identite::AutoriteAppareils::accepter_rotation`]).

use central_remote_protocol::rotation::{message_rotation, octets_rotation, MAGIC_ROTATION};
pub use central_remote_protocol::rotation::{TAILLE_MAX_TEXTE, TAILLE_ROTATION};
use ed25519_dalek::{Signature, VerifyingKey};
use miyauth::CogId;

/// Refus d'une demande de rotation (toute variante = refus).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RefusRotation {
    /// Texte non décodable, longueur ou en-tête inattendus.
    #[error("demande de rotation mal formée (MRA1 de 204 octets attendu)")]
    Format,
    /// Échéance passée ou trop lointaine.
    #[error("demande de rotation expirée ou d'échéance trop lointaine")]
    Echeance,
    /// Clé faible ou invalide, ou clé ancienne égale à la nouvelle.
    #[error("clé d'appareil invalide")]
    Cle,
    /// Signature de possession ou d'autorisation invalide.
    #[error("preuve de rotation invalide")]
    Signature,
}

/// Demande de rotation décodée (non vérifiée).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemandeRotation {
    /// Nouvelle clé publique d'appareil.
    pub nouvelle: [u8; 32],
    /// Échéance (secondes Unix).
    pub pas_apres: u64,
    /// Signature du message par `nouvelle` (possession).
    pub preuve: [u8; 64],
    /// Clé publique d'appareil à remplacer.
    pub ancienne: [u8; 32],
    /// Signature du même message par `ancienne` (autorisation).
    pub autorisation: [u8; 64],
}

/// Octets signés par les deux clés pour le COG `cog`.
pub fn message(cog: &CogId, ancienne: &[u8; 32], nouvelle: &[u8; 32], pas_apres: u64) -> Option<Vec<u8>> {
    message_rotation(cog.as_str(), ancienne, nouvelle, pas_apres)
}

fn cle_valide(cle: &[u8; 32]) -> Option<VerifyingKey> {
    VerifyingKey::from_bytes(cle).ok().filter(|k| !k.is_weak())
}

fn verifier_signature(cle: &VerifyingKey, message: &[u8], sig: &[u8; 64]) -> Result<(), RefusRotation> {
    cle.verify_strict(message, &Signature::from_bytes(sig))
        .map_err(|_| RefusRotation::Signature)
}

fn champ<const N: usize>(o: &[u8], debut: usize) -> Result<[u8; N], RefusRotation> {
    o.get(debut..debut + N)
        .and_then(|t| <[u8; N]>::try_from(t).ok())
        .ok_or(RefusRotation::Format)
}

impl DemandeRotation {
    /// Décode le texte base64 URL (`MRA1`, 204 octets exactement).
    pub fn decoder(texte: &str) -> Result<Self, RefusRotation> {
        let t = texte.trim();
        if t.is_empty() || t.len() > TAILLE_MAX_TEXTE {
            return Err(RefusRotation::Format);
        }
        let o = miyauth::http::b64_decoder(t).ok_or(RefusRotation::Format)?;
        if o.len() != TAILLE_ROTATION || o.get(..4) != Some(&MAGIC_ROTATION[..]) {
            return Err(RefusRotation::Format);
        }
        Ok(Self {
            nouvelle: champ(&o, 4)?,
            pas_apres: u64::from_be_bytes(champ(&o, 36)?),
            preuve: champ(&o, 44)?,
            ancienne: champ(&o, 108)?,
            autorisation: champ(&o, 140)?,
        })
    }

    /// Encode au format de transport.
    pub fn encoder(&self) -> String {
        miyauth::http::b64_encoder(&octets_rotation(
            &self.nouvelle,
            self.pas_apres,
            &self.preuve,
            &self.ancienne,
            &self.autorisation,
        ))
    }

    /// Vérifie échéance, clés et les deux signatures pour le COG `cog` à
    /// `maintenant`.
    pub fn verifier(&self, cog: &CogId, maintenant: u64) -> Result<(), RefusRotation> {
        let limite = maintenant
            .saturating_add(miyauth::DUREE_MAX_LIAISON_SECS)
            .saturating_add(miyusceau::TOLERANCE_HORLOGE_SECS);
        if self.pas_apres < maintenant || self.pas_apres > limite {
            return Err(RefusRotation::Echeance);
        }
        if self.ancienne == self.nouvelle {
            return Err(RefusRotation::Cle);
        }
        let nouvelle = cle_valide(&self.nouvelle).ok_or(RefusRotation::Cle)?;
        let ancienne = cle_valide(&self.ancienne).ok_or(RefusRotation::Cle)?;
        let m = message(cog, &self.ancienne, &self.nouvelle, self.pas_apres).ok_or(RefusRotation::Format)?;
        verifier_signature(&nouvelle, &m, &self.preuve)?;
        verifier_signature(&ancienne, &m, &self.autorisation)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    pub(crate) fn publique(graine: &[u8; 32]) -> [u8; 32] {
        SigningKey::from_bytes(graine).verifying_key().to_bytes()
    }

    fn signer(graine: &[u8; 32], m: &[u8]) -> [u8; 64] {
        SigningKey::from_bytes(graine).sign(m).to_bytes()
    }

    /// Demande de rotation `ancienne` → `nouvelle` (graines) pour `cog`.
    pub(crate) fn demande(cog: &CogId, nouvelle: &[u8; 32], ancienne: &[u8; 32], pas_apres: u64) -> DemandeRotation {
        let (cle, vieille) = (publique(nouvelle), publique(ancienne));
        let m = message(cog, &vieille, &cle, pas_apres).unwrap();
        DemandeRotation {
            nouvelle: cle,
            pas_apres,
            preuve: signer(nouvelle, &m),
            ancienne: vieille,
            autorisation: signer(ancienne, &m),
        }
    }

    fn cog() -> CogId {
        CogId::new(&miyusceau::cog_id_depuis_cle(&publique(&[3; 32]))).unwrap()
    }

    /// Vecteur de référence partagé avec `apps/central-mobile` (même texte attendu).
    const VECTEUR: &str = include_str!("../../central-remote-protocol/src/rotation.vecteur");
    /// Demande `MLA2` de rotation de MiyuCloud (mêmes clés, même COG, même échéance).
    const VECTEUR_MLA2: &str =
        include_str!("../../../apps/miyucloud/src/infrastructure/services/miyu_liaison_appareil.vecteur");

    #[test]
    fn shared_test_vector_matches_mobile_encoding() {
        let d = demande(&cog(), &[1; 32], &[2; 32], 1_800_000_000);
        assert_eq!(d.encoder(), VECTEUR.trim());
        assert_eq!(DemandeRotation::decoder(VECTEUR).unwrap(), d);
        assert!(d.verifier(&cog(), 1_800_000_000 - 60).is_ok());
    }

    #[test]
    fn miyucloud_mla2_request_is_not_a_central_rotation() {
        // En-tête MLA2 : refusé au décodage.
        assert_eq!(DemandeRotation::decoder(VECTEUR_MLA2), Err(RefusRotation::Format));
        // Même en réétiquetant l'en-tête, les signatures MLA2 ne valent pas ici
        // (domaine différent) ; et réciproquement une demande MRA1 ne porte
        // aucune signature du message de liaison MLA2.
        let mut o = miyauth::http::b64_decoder(VECTEUR_MLA2.trim()).unwrap();
        o[..4].copy_from_slice(&MAGIC_ROTATION);
        let d = DemandeRotation::decoder(&miyauth::http::b64_encoder(&o)).unwrap();
        assert_eq!(d.verifier(&cog(), 1_800_000_000 - 60), Err(RefusRotation::Signature));
        let central = demande(&cog(), &[1; 32], &[2; 32], 1_800_000_000);
        let liaison = miyauth::message_liaison(&cog(), &cog(), &central.nouvelle, central.pas_apres);
        let nouvelle = VerifyingKey::from_bytes(&central.nouvelle).unwrap();
        assert!(nouvelle.verify_strict(&liaison, &Signature::from_bytes(&central.preuve)).is_err());
    }

    #[test]
    fn deadline_is_enforced() {
        let t = 1_000_000;
        assert_eq!(demande(&cog(), &[1; 32], &[2; 32], t - 1).verifier(&cog(), t), Err(RefusRotation::Echeance));
        let loin = t + miyauth::DUREE_MAX_LIAISON_SECS + miyusceau::TOLERANCE_HORLOGE_SECS + 1;
        assert_eq!(demande(&cog(), &[1; 32], &[2; 32], loin).verifier(&cog(), t), Err(RefusRotation::Echeance));
        assert!(demande(&cog(), &[1; 32], &[2; 32], loin - 1).verifier(&cog(), t).is_ok());
    }

    #[test]
    fn signatures_bind_cog_keys_and_deadline() {
        let t = 1_000_000;
        let d = demande(&cog(), &[1; 32], &[2; 32], t + 60);
        assert!(d.verifier(&cog(), t).is_ok());
        // Autre COG.
        let autre = CogId::new(&miyusceau::cog_id_depuis_cle(&publique(&[9; 32]))).unwrap();
        assert_eq!(d.verifier(&autre, t), Err(RefusRotation::Signature));
        // Échéance modifiée.
        let mut e = d.clone();
        e.pas_apres += 1;
        assert_eq!(e.verifier(&cog(), t), Err(RefusRotation::Signature));
        // Nouvelle clé substituée (possession d'autrui).
        let mut e = d.clone();
        e.nouvelle = publique(&[7; 32]);
        assert_eq!(e.verifier(&cog(), t), Err(RefusRotation::Signature));
        // Ancienne clé substituée (autorisation d'autrui).
        let mut e = d.clone();
        e.ancienne = publique(&[7; 32]);
        assert_eq!(e.verifier(&cog(), t), Err(RefusRotation::Signature));
        // Autorisation remplacée par la preuve de possession.
        let mut e = d.clone();
        e.autorisation = e.preuve;
        assert_eq!(e.verifier(&cog(), t), Err(RefusRotation::Signature));
    }

    #[test]
    fn same_or_weak_key_refused() {
        let t = 1_000_000;
        let d = demande(&cog(), &[1; 32], &[1; 32], t + 60);
        assert_eq!(d.verifier(&cog(), t), Err(RefusRotation::Cle));
        let mut e = demande(&cog(), &[1; 32], &[2; 32], t + 60);
        e.ancienne = [0; 32];
        assert_eq!(e.verifier(&cog(), t), Err(RefusRotation::Cle));
        let mut e = demande(&cog(), &[1; 32], &[2; 32], t + 60);
        e.nouvelle = [0; 32];
        assert_eq!(e.verifier(&cog(), t), Err(RefusRotation::Cle));
    }

    #[test]
    fn simple_link_and_malformed_text_refused() {
        let d = demande(&cog(), &[1; 32], &[2; 32], 1_000_060);
        let texte = d.encoder();
        let octets = miyauth::http::b64_decoder(&texte).unwrap();
        // Forme tronquée (108 octets, possession seule) : refusée par Central.
        let simple = miyauth::http::b64_encoder(&octets[..108]);
        assert_eq!(DemandeRotation::decoder(&simple), Err(RefusRotation::Format));
        // En-tête altéré.
        let mut autre = octets.clone();
        autre[3] = b'2';
        assert_eq!(DemandeRotation::decoder(&miyauth::http::b64_encoder(&autre)), Err(RefusRotation::Format));
        // Octet en trop, vide, non base64, trop long.
        let mut long = octets;
        long.push(0);
        assert_eq!(DemandeRotation::decoder(&miyauth::http::b64_encoder(&long)), Err(RefusRotation::Format));
        assert_eq!(DemandeRotation::decoder(""), Err(RefusRotation::Format));
        assert_eq!(DemandeRotation::decoder("pas du base64 !"), Err(RefusRotation::Format));
        assert_eq!(DemandeRotation::decoder(&"A".repeat(TAILLE_MAX_TEXTE + 1)), Err(RefusRotation::Format));
    }
}
