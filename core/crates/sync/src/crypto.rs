//! Cryptographic formats for encrypted WebDAV synchronization.

use argon2::{Algorithm, Argon2, Params, Version};
use base64ct::{Base64, Encoding};
use ring::rand::SecureRandom;
use ring::{aead, hkdf, hmac, rand};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{Error, Result};

pub(crate) const KEY_FILE_NAME: &str = "hamsternut-key.json";
pub(crate) const ENCRYPTED_PREFIX: &str = "hamsternut-encrypted/";

const KEY_AAD: &[u8] = b"hamsternut key v1";
const CONTENT_INFO: &[u8] = b"hamsternut content v1";
const NAME_INFO: &[u8] = b"hamsternut name v1";
const CONTENT_MAGIC: &[u8; 4] = b"HNE1";
const NAME_SEGMENT_LEN: usize = 200;
const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

#[cfg(not(test))]
const KDF_COST: (u32, u32, u32) = (65536, 3, 1);
#[cfg(test)]
const KDF_COST: (u32, u32, u32) = (32, 1, 1);

fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::Invalid("secure random generation failed".into()))?;
    Ok(bytes)
}

fn check_password(password: &str) -> Result<()> {
    if password.chars().count() < 12 {
        return Err(Error::WeakPassword);
    }
    Ok(())
}

fn derive_key(secret: &[u8], salt: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
    let info = [info];
    let mut key = Zeroizing::new([0; 32]);
    prk.expand(&info, hkdf::HKDF_SHA256)
        .expect("valid HKDF output length")
        .fill(&mut *key)
        .expect("32-byte HKDF output");
    key
}

fn aead_key(key: &[u8; 32]) -> aead::LessSafeKey {
    aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key).expect("32-byte AEAD key"),
    )
}

fn seal(key: &[u8; 32], nonce: [u8; 12], aad: &[u8], bytes: &mut Vec<u8>) -> Result<()> {
    aead_key(key)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(aad),
            bytes,
        )
        .map_err(|_| Error::Invalid("encryption failed".into()))
}

fn open<'a>(
    key: &[u8; 32],
    nonce: [u8; 12],
    aad: &[u8],
    bytes: &'a mut [u8],
) -> Result<&'a mut [u8]> {
    aead_key(key)
        .open_in_place(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(aad),
            bytes,
        )
        .map_err(|_| Error::Decrypt)
}

fn decode_fixed<const N: usize>(encoded: &str) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    let decoded = Base64::decode(encoded, &mut bytes)
        .map_err(|_| Error::Invalid("invalid key file base64".into()))?;
    if decoded.len() != N {
        return Err(Error::Invalid("invalid key file field length".into()));
    }
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum KeyState {
    Active,
    Encrypting,
    Decrypting,
}

#[derive(Serialize, Deserialize)]
struct Kdf {
    alg: String,
    m_kib: u32,
    t: u32,
    p: u32,
    salt: String,
}

impl Kdf {
    fn new() -> Result<Self> {
        let (m_kib, t, p) = KDF_COST;
        Ok(Self {
            alg: "argon2id".into(),
            m_kib,
            t,
            p,
            salt: Base64::encode_string(&random_bytes::<16>()?),
        })
    }

    fn params(&self) -> Result<Params> {
        // 限制來自遠端的不可信 KDF 參數，避免耗盡記憶體或長時間佔用 CPU。
        if self.alg != "argon2id" || self.m_kib > 262144 || self.t > 10 || self.p > 8 {
            return Err(Error::Invalid(
                "unsupported key derivation parameters".into(),
            ));
        }
        Params::new(self.m_kib, self.t, self.p, Some(32))
            .map_err(|_| Error::Invalid("invalid key derivation parameters".into()))
    }

    fn kek(&self, password: &str) -> Result<Zeroizing<[u8; 32]>> {
        let salt = decode_fixed::<16>(&self.salt)?;
        let mut key = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, self.params()?)
            .hash_password_into(password.as_bytes(), &salt, &mut *key)
            .map_err(|_| Error::Invalid("key derivation failed".into()))?;
        Ok(key)
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct KeyFile {
    version: u32,
    pub(crate) state: KeyState,
    pub(crate) key_id: String,
    kdf: Kdf,
    nonce: String,
    wrapped_key: String,
}

impl KeyFile {
    pub(crate) fn create(password: &str) -> Result<(Self, MasterKey)> {
        check_password(password)?;
        let master = MasterKey::from_bytes(random_bytes()?);
        let key_id = random_bytes::<16>()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let file = Self::wrap(&master, password, key_id, KeyState::Active)?;
        Ok((file, master))
    }

    fn wrap(master: &MasterKey, password: &str, key_id: String, state: KeyState) -> Result<Self> {
        let kdf = Kdf::new()?;
        let kek = kdf.kek(password)?;
        let nonce = random_bytes()?;
        let mut wrapped = Zeroizing::new(Vec::with_capacity(48));
        wrapped.extend_from_slice(master.to_bytes());
        seal(&kek, nonce, KEY_AAD, &mut wrapped)?;
        Ok(Self {
            version: 1,
            state,
            key_id,
            kdf,
            nonce: Base64::encode_string(&nonce),
            wrapped_key: Base64::encode_string(&wrapped),
        })
    }

    pub(crate) fn unlock(&self, password: &str) -> Result<MasterKey> {
        let nonce = decode_fixed::<12>(&self.nonce)?;
        let mut wrapped = Zeroizing::new(decode_fixed::<48>(&self.wrapped_key)?);
        let kek = self.kdf.kek(password)?;
        let bytes: &[u8] =
            open(&kek, nonce, KEY_AAD, &mut *wrapped).map_err(|_| Error::WrongPassword)?;
        Ok(MasterKey::from_bytes(
            bytes.try_into().map_err(|_| Error::Decrypt)?,
        ))
    }

    pub(crate) fn rewrap(&self, old: &str, new: &str) -> Result<(Self, MasterKey)> {
        check_password(new)?;
        let master = self.unlock(old)?;
        let updated = Self::wrap(&master, new, self.key_id.clone(), self.state)?;
        Ok((updated, master))
    }

    pub(crate) fn to_json(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(|_| Error::Invalid("invalid key file".into()))
    }

    pub(crate) fn from_json(json: &[u8]) -> Result<Self> {
        let file: Self =
            serde_json::from_slice(json).map_err(|_| Error::Invalid("invalid key file".into()))?;
        if file.version != 1
            || file.key_id.len() != 32
            || !file
                .key_id
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(Error::Invalid("invalid key file version or ID".into()));
        }
        file.kdf.params()?;
        decode_fixed::<16>(&file.kdf.salt)?;
        decode_fixed::<12>(&file.nonce)?;
        decode_fixed::<48>(&file.wrapped_key)?;
        Ok(file)
    }
}

pub(crate) struct MasterKey(Zeroizing<[u8; 32]>);

impl MasterKey {
    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub(crate) fn to_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    fn content_key(&self, salt: &[u8]) -> Zeroizing<[u8; 32]> {
        let root = derive_key(self.to_bytes(), b"", CONTENT_INFO);
        derive_key(&*root, salt, b"")
    }

    pub(crate) fn encrypt_content(&self, path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        let salt = random_bytes::<32>()?;
        let key = self.content_key(&salt);
        let mut ciphertext = bytes.to_vec();
        // 每次寫入使用新的隨機 salt 派生金鑰，因此 nonce 可以固定為零。
        seal(&key, [0; 12], path.as_bytes(), &mut ciphertext)?;
        let mut result = Vec::with_capacity(36 + ciphertext.len());
        result.extend_from_slice(CONTENT_MAGIC);
        result.extend_from_slice(&salt);
        result.extend_from_slice(&ciphertext);
        Ok(result)
    }

    pub(crate) fn decrypt_content(&self, path: &str, bytes: &[u8]) -> Result<Vec<u8>> {
        if bytes.len() < 36 + 16 || !bytes.starts_with(CONTENT_MAGIC) {
            return Err(Error::Decrypt);
        }
        let key = self.content_key(&bytes[4..36]);
        let mut plaintext = bytes[36..].to_vec();
        let len = open(&key, [0; 12], path.as_bytes(), &mut plaintext)?.len();
        plaintext.truncate(len);
        Ok(plaintext)
    }

    pub(crate) fn encrypt_name(&self, path: &str) -> Result<String> {
        if path.is_empty() || path.contains('\0') {
            return Err(Error::Invalid(
                "path is empty or contains a NUL byte".into(),
            ));
        }
        let key = derive_key(self.to_bytes(), b"", NAME_INFO);
        let mut padded = path.as_bytes().to_vec();
        padded.resize(padded.len().div_ceil(32) * 32, 0);
        let nonce = name_nonce(&key, &padded);
        seal(&key, nonce, b"", &mut padded)?;
        let mut bytes = nonce.to_vec();
        bytes.extend_from_slice(&padded);
        Ok(encode_name(&bytes))
    }

    pub(crate) fn decrypt_name(&self, name: &str) -> Result<String> {
        let mut bytes = decode_name(name)?;
        if bytes.len() < 12 + 16 {
            return Err(Error::Decrypt);
        }
        let key = derive_key(self.to_bytes(), b"", NAME_INFO);
        let nonce = bytes[..12].try_into().map_err(|_| Error::Decrypt)?;
        let padded = open(&key, nonce, b"", &mut bytes[12..])?;
        if !padded.len().is_multiple_of(32) || name_nonce(&key, padded) != nonce {
            return Err(Error::Decrypt);
        }
        let len = padded.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        if len == 0 || padded[..len].contains(&0) || len.div_ceil(32) * 32 != padded.len() {
            return Err(Error::Decrypt);
        }
        String::from_utf8(padded[..len].to_vec()).map_err(|_| Error::Decrypt)
    }
}

fn name_nonce(key: &[u8; 32], padded: &[u8]) -> [u8; 12] {
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), padded);
    tag.as_ref()[..12].try_into().expect("12-byte nonce")
}

fn encode_name(bytes: &[u8]) -> String {
    let mut result = String::new();
    let mut buffer = 0u16;
    let mut bits = 0;
    let mut segment_len = 0;
    let mut push = |value: u16| {
        if segment_len == NAME_SEGMENT_LEN {
            result.push('/');
            segment_len = 0;
        }
        result.push(BASE32[value as usize] as char);
        segment_len += 1;
    };
    for &byte in bytes {
        buffer = (buffer << 8) | u16::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            push((buffer >> bits) & 31);
        }
    }
    if bits != 0 {
        push((buffer << (5 - bits)) & 31);
    }
    result
}

fn decode_name(name: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = 0u16;
    let mut bits = 0;
    for byte in name.bytes().filter(|&b| b != b'/') {
        let value = match byte {
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return Err(Error::Decrypt),
        };
        buffer = (buffer << 5) | u16::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    // 同時檢查 base32 的尾端位元與斜線位置是否為唯一的標準編碼。
    if encode_name(&bytes) != name {
        return Err(Error::Decrypt);
    }
    Ok(bytes)
}

pub(crate) fn generate_passphrase() -> String {
    const ALPHABET: &[u8; 32] = b"23456789abcdefghijkmnpqrstuvwxyz";
    // 24 個各自均勻分佈的 5-bit 字元提供 120 bits 熵。
    random_bytes::<24>()
        .expect("secure random generation failed")
        .iter()
        .map(|byte| ALPHABET[(byte & 31) as usize] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "correct horse battery staple";
    const NEW_PASSWORD: &str = "新的密碼有十二個字元以上";

    #[test]
    fn content_round_trip() {
        let key = MasterKey::from_bytes([42; 32]);
        for (path, bytes) in [
            ("folder/note.md", b"hello".as_slice()),
            ("資料夾/筆記.md", "繁體中文".as_bytes()),
            ("empty/", b"".as_slice()),
        ] {
            let encrypted = key.encrypt_content(path, bytes).unwrap();
            assert!(encrypted.starts_with(b"HNE1"));
            assert_eq!(encrypted.len(), 36 + bytes.len() + 16);
            assert_eq!(key.decrypt_content(path, &encrypted).unwrap(), bytes);
            assert_ne!(key.encrypt_content(path, bytes).unwrap(), encrypted);
        }
    }

    #[test]
    fn name_round_trip_and_determinism() {
        let key = MasterKey::from_bytes([42; 32]);
        let long = format!("{}note.md", "資料夾/long-folder/".repeat(40));
        for path in [
            "folder/note.md",
            "資料夾/筆記.md",
            &long,
            "empty/",
            "資料夾/",
        ] {
            let name = key.encrypt_name(path).unwrap();
            assert_eq!(key.decrypt_name(&name).unwrap(), path);
            assert_eq!(key.encrypt_name(path).unwrap(), name);
            assert!(name.split('/').all(|s| !s.is_empty() && s.len() <= 200));
            assert!(name.bytes().all(|b| BASE32.contains(&b) || b == b'/'));
        }
        let name = key.encrypt_name(&long).unwrap();
        assert!(name.contains('/'));
        assert!(name
            .rsplit_once('/')
            .unwrap()
            .0
            .split('/')
            .all(|s| s.len() == 200));
        assert_ne!(
            key.encrypt_name("empty").unwrap(),
            key.encrypt_name("empty/").unwrap()
        );
        assert_ne!(
            key.encrypt_name("a/note.md").unwrap(),
            key.encrypt_name("b/note.md").unwrap()
        );
    }

    #[test]
    fn name_padding_and_segment_boundaries() {
        let key = MasterKey::from_bytes([42; 32]);
        for len in [31, 32, 33, 64] {
            let path = "a".repeat(len);
            let name = key.encrypt_name(&path).unwrap();
            assert_eq!(key.decrypt_name(&name).unwrap(), path);
        }

        // With the nonce and tag, 1472 bytes encode to exactly 2400 characters.
        let path = "a".repeat(1472);
        let name = key.encrypt_name(&path).unwrap();
        assert_eq!(name.split('/').count(), 12);
        assert!(name.split('/').all(|segment| segment.len() == 200));
        assert!(!name.ends_with('/'));
        assert_eq!(key.decrypt_name(&name).unwrap(), path);
    }

    #[test]
    fn invalid_name_paths() {
        let key = MasterKey::from_bytes([42; 32]);
        for path in ["", "\0", "a\0b", "a\0"] {
            assert!(matches!(key.encrypt_name(path), Err(Error::Invalid(_))));
        }

        let name_key = derive_key(key.to_bytes(), b"", NAME_INFO);
        for path in [b"".as_slice(), b"a\0b".as_slice()] {
            let mut padded = path.to_vec();
            padded.resize(padded.len().div_ceil(32) * 32, 0);
            let nonce = name_nonce(&name_key, &padded);
            seal(&name_key, nonce, b"", &mut padded).unwrap();
            let mut bytes = nonce.to_vec();
            bytes.extend_from_slice(&padded);
            assert!(matches!(
                key.decrypt_name(&encode_name(&bytes)),
                Err(Error::Decrypt)
            ));
        }
    }

    #[test]
    fn base32_rfc4648() {
        for (plain, encoded) in [("f", "my"), ("foo", "mzxw6"), ("foobar", "mzxw6ytboi")] {
            assert_eq!(encode_name(plain.as_bytes()), encoded);
            assert_eq!(decode_name(encoded).unwrap(), plain.as_bytes());
        }
        assert!(decode_name("mz").is_err());
        assert!(decode_name("m/y").is_err());
    }

    #[test]
    fn tampered_ciphertext_and_path_swap() {
        let key = MasterKey::from_bytes([42; 32]);
        let other = MasterKey::from_bytes([43; 32]);
        let mut content = key.encrypt_content("a.md", b"hello").unwrap();
        assert!(matches!(
            key.decrypt_content("b.md", &content),
            Err(Error::Decrypt)
        ));
        assert!(matches!(
            other.decrypt_content("a.md", &content),
            Err(Error::Decrypt)
        ));
        for index in [0, 4, content.len() - 1] {
            content[index] ^= 1;
            assert!(matches!(
                key.decrypt_content("a.md", &content),
                Err(Error::Decrypt)
            ));
            content[index] ^= 1;
        }
        assert!(key.decrypt_content("a.md", &content[..20]).is_err());

        let name = key.encrypt_name("a.md").unwrap();
        assert!(matches!(other.decrypt_name(&name), Err(Error::Decrypt)));
        let mut bytes = decode_name(&name).unwrap();
        for index in [0, bytes.len() - 1] {
            bytes[index] ^= 1;
            assert!(matches!(
                key.decrypt_name(&encode_name(&bytes)),
                Err(Error::Decrypt)
            ));
            bytes[index] ^= 1;
        }
    }

    #[test]
    fn key_file_json_round_trip_and_wrong_password() {
        let (mut file, master) = KeyFile::create(PASSWORD).unwrap();
        file.state = KeyState::Encrypting;
        let json = file.to_json().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(value["version"], 1);
        assert_eq!(value["state"], "encrypting");
        assert_eq!(value["kdf"]["alg"], "argon2id");
        assert_eq!(value["kdf"]["m_kib"], KDF_COST.0);
        assert_eq!(value["kdf"]["t"], KDF_COST.1);
        assert_eq!(value["kdf"]["p"], KDF_COST.2);
        let restored = KeyFile::from_json(&json).unwrap();
        assert_eq!(restored.key_id, file.key_id);
        assert_eq!(restored.to_json().unwrap(), json);
        assert!(restored.unlock(PASSWORD).unwrap().to_bytes() == master.to_bytes());
        assert!(matches!(restored.unlock("bad"), Err(Error::WrongPassword)));
    }

    #[test]
    fn key_file_json_rejects_invalid_fields() {
        use serde_json::json;

        let (file, _) = KeyFile::create(PASSWORD).unwrap();
        let value = serde_json::to_value(&file).unwrap();
        for (field, replacement) in [
            ("/version", json!(2)),
            ("/key_id", json!("A".repeat(32))),
            ("/key_id", json!("g".repeat(32))),
            ("/key_id", json!("a".repeat(31))),
            ("/key_id", json!("a".repeat(33))),
            ("/kdf/alg", json!("argon2i")),
            ("/kdf/m_kib", json!(7)),
            ("/kdf/m_kib", json!(262145)),
            ("/kdf/t", json!(0)),
            ("/kdf/t", json!(11)),
            ("/kdf/p", json!(0)),
            ("/kdf/p", json!(9)),
        ] {
            let mut invalid = value.clone();
            *invalid.pointer_mut(field).unwrap() = replacement;
            assert!(
                matches!(
                    KeyFile::from_json(&serde_json::to_vec(&invalid).unwrap()),
                    Err(Error::Invalid(_))
                ),
                "accepted invalid field {field}"
            );
        }

        for (field, len) in [("/kdf/salt", 16usize), ("/nonce", 12), ("/wrapped_key", 48)] {
            for replacement in [
                "!".repeat(len.div_ceil(3) * 4),
                Base64::encode_string(&vec![0; len - 1]),
                Base64::encode_string(&vec![0; len + 1]),
            ] {
                let mut invalid = value.clone();
                *invalid.pointer_mut(field).unwrap() = json!(replacement);
                assert!(
                    matches!(
                        KeyFile::from_json(&serde_json::to_vec(&invalid).unwrap()),
                        Err(Error::Invalid(_))
                    ),
                    "accepted invalid field {field}"
                );
            }
        }
    }

    #[test]
    fn rewrap_keeps_master_key() {
        let (mut file, master) = KeyFile::create(PASSWORD).unwrap();
        file.state = KeyState::Decrypting;
        assert!(matches!(
            file.rewrap("bad", NEW_PASSWORD),
            Err(Error::WrongPassword)
        ));
        let (updated, unwrapped) = file.rewrap(PASSWORD, NEW_PASSWORD).unwrap();
        assert!(unwrapped.to_bytes() == master.to_bytes());
        assert_eq!(updated.key_id, file.key_id);
        assert!(updated.state == file.state);
        assert_ne!(updated.kdf.salt, file.kdf.salt);
        assert_ne!(updated.nonce, file.nonce);
        assert!(updated.unlock(NEW_PASSWORD).unwrap().to_bytes() == master.to_bytes());
        assert!(matches!(
            updated.unlock(PASSWORD),
            Err(Error::WrongPassword)
        ));
    }

    #[test]
    fn password_length_in_unicode_scalars() {
        let short = "中".repeat(11);
        let minimum = "中".repeat(12);
        assert!(KeyFile::create(&short).is_err());
        let (file, master) = KeyFile::create(&minimum).unwrap();
        assert!(file.rewrap(&minimum, &short).is_err());
        // 模擬已存在的短密碼，確認解鎖時不限制長度。
        let short_file = KeyFile::wrap(&master, &short, file.key_id, file.state).unwrap();
        assert!(short_file.unlock(&short).unwrap().to_bytes() == master.to_bytes());
    }

    #[test]
    fn passphrase_length_alphabet_and_randomness() {
        let password = generate_passphrase();
        let other = generate_passphrase();
        for passphrase in [&password, &other] {
            assert_eq!(passphrase.len(), 24);
            assert!(passphrase
                .bytes()
                .all(|byte| b"23456789abcdefghijkmnpqrstuvwxyz".contains(&byte)));
        }
        assert_ne!(password, other);
        assert!(KeyFile::create(&password).is_ok());
    }
}
