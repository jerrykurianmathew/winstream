use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha2::Sha256;

type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;
type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
type HmacSha256 = Hmac<Sha256>;

pub fn b64_encode(input: &str) -> String {
    STANDARD.encode(input.as_bytes())
}

pub fn b64_decode(input: &str) -> String {
    let clean: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    let decoded = STANDARD
        .decode(&clean)
        .or_else(|_| STANDARD_NO_PAD.decode(&clean))
        .or_else(|_| URL_SAFE.decode(&clean))
        .or_else(|_| URL_SAFE_NO_PAD.decode(&clean));
    match decoded {
        Ok(bytes) => String::from_utf8_lossy(&bytes).to_string(),
        Err(_) => String::new(),
    }
}

pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Pure-Rust Dean Edwards `eval(function(p,a,c,k,e,d){...}('payload',radix,count,'sym|tab'.split('|')))` unpacker.
pub fn unpack_js(source: &str) -> String {
    let Some(start) = find_packer_args(source) else {
        return source.to_string();
    };
    let Some((payload, radix, count, symtab)) = parse_packer_tuple(&source[start..]) else {
        return source.to_string();
    };
    if !(2..=62).contains(&radix) || symtab.is_empty() {
        return source.to_string();
    }

    let mut out = String::with_capacity(payload.len() * 2);
    let chars: Vec<char> = payload.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_alphanumeric() {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_alphanumeric() {
                j += 1;
            }
            let token: String = chars[i..j].iter().collect();
            if let Some(idx) = decode_base(&token, radix) {
                if idx < count && idx < symtab.len() && !symtab[idx].is_empty() {
                    out.push_str(&symtab[idx]);
                } else {
                    out.push_str(&token);
                }
            } else {
                out.push_str(&token);
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn find_packer_args(src: &str) -> Option<usize> {
    let marker = src.find("}(")?;
    Some(marker + 2)
}

fn parse_js_quoted(s: &str) -> Option<(String, usize)> {
    let mut chars = s.char_indices();
    let (_, quote) = chars.next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in chars {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '\'' => out.push('\''),
                '"' => out.push('"'),
                other => out.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return Some((out, idx + ch.len_utf8()));
        } else {
            out.push(ch);
        }
    }
    None
}

fn parse_packer_tuple(s: &str) -> Option<(String, usize, usize, Vec<String>)> {
    let s = s.trim_start();
    let (payload, consumed) = parse_js_quoted(s)?;
    let rest = s[consumed..].trim_start().strip_prefix(',')?.trim_start();

    let comma1 = rest.find(',')?;
    let radix = rest[..comma1].trim().parse::<usize>().ok()?;
    let rest = rest[comma1 + 1..].trim_start();

    let comma2 = rest.find(',')?;
    let count = rest[..comma2].trim().parse::<usize>().ok()?;
    let rest = rest[comma2 + 1..].trim_start();

    let (raw_symtab, _) = parse_js_quoted(rest)?;
    let symtab: Vec<String> = raw_symtab.split('|').map(|p| p.to_string()).collect();
    Some((payload, radix, count, symtab))
}

fn decode_base(token: &str, radix: usize) -> Option<usize> {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut value: usize = 0;
    for b in token.bytes() {
        let digit = ALPHABET.iter().position(|&c| c == b)?;
        if digit >= radix {
            return None;
        }
        value = value.checked_mul(radix)?.checked_add(digit)?;
    }
    Some(value)
}

pub fn md5_hex(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn hmac_sha256_hex(key: &str, message: &str) -> String {
    let Ok(mut mac) = HmacSha256::new_from_slice(key.as_bytes()) else {
        return String::new();
    };
    mac.update(message.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// CryptoJS-compatible OpenSSL EVP_BytesToKey (MD5) key/IV derivation for `Salted__` payloads.
fn evp_bytes_to_key(password: &[u8], salt: &[u8], key_len: usize, iv_len: usize) -> (Vec<u8>, Vec<u8>) {
    let mut derived = Vec::with_capacity(key_len + iv_len);
    let mut prev: Vec<u8> = Vec::new();
    while derived.len() < key_len + iv_len {
        let mut hasher = Md5::new();
        if !prev.is_empty() {
            hasher.update(&prev);
        }
        hasher.update(password);
        hasher.update(salt);
        prev = hasher.finalize().to_vec();
        derived.extend_from_slice(&prev);
    }
    let key = derived[..key_len].to_vec();
    let iv = derived[key_len..key_len + iv_len].to_vec();
    (key, iv)
}

/// Decrypts CryptoJS OpenSSL-formatted (`Salted__` + 8-byte salt + AES-256-CBC PKCS7) Base64 ciphertext.
pub fn decrypt_aes_cryptojs(ciphertext_b64: &str, passphrase: &str) -> String {
    let clean: String = ciphertext_b64.chars().filter(|c| !c.is_whitespace()).collect();
    let Ok(raw) = STANDARD.decode(&clean) else {
        return String::new();
    };
    if raw.len() < 16 || &raw[..8] != b"Salted__" {
        return String::new();
    }
    let salt = &raw[8..16];
    let mut data = raw[16..].to_vec();
    let (key, iv) = evp_bytes_to_key(passphrase.as_bytes(), salt, 32, 16);
    let Ok(dec) = Aes256CbcDec::new_from_slices(&key, &iv) else {
        return String::new();
    };
    let Ok(plain) = dec.decrypt_padded_mut::<Pkcs7>(&mut data) else {
        return String::new();
    };
    String::from_utf8_lossy(plain).to_string()
}

/// Encrypts UTF-8 plaintext into CryptoJS OpenSSL-formatted Base64 ciphertext using AES-256-CBC PKCS7.
pub fn encrypt_aes_cryptojs(plaintext: &str, passphrase: &str) -> String {
    let salt_bytes = uuid::Uuid::new_v4().into_bytes();
    let salt = &salt_bytes[..8];
    let (key, iv) = evp_bytes_to_key(passphrase.as_bytes(), salt, 32, 16);
    let Ok(enc) = Aes256CbcEnc::new_from_slices(&key, &iv) else {
        return String::new();
    };
    let plain_bytes = plaintext.as_bytes();
    let mut buf = vec![0u8; plain_bytes.len() + 16];
    buf[..plain_bytes.len()].copy_from_slice(plain_bytes);
    let Ok(ct) = enc.encrypt_padded_mut::<Pkcs7>(&mut buf, plain_bytes.len()) else {
        return String::new();
    };
    let mut out = Vec::with_capacity(16 + ct.len());
    out.extend_from_slice(b"Salted__");
    out.extend_from_slice(salt);
    out.extend_from_slice(ct);
    STANDARD.encode(out)
}

/// Direct AES-128/256-CBC decrypt with explicit UTF-8/padded key & IV (returns UTF-8 string).
pub fn decrypt_aes_cbc(ciphertext_b64: &str, key_str: &str, iv_str: &str) -> String {
    let clean: String = ciphertext_b64.chars().filter(|c| !c.is_whitespace()).collect();
    let Ok(mut data) = STANDARD.decode(&clean) else {
        return String::new();
    };
    let kb = key_str.as_bytes();
    let mut iv = [0u8; 16];
    let iv_src = iv_str.as_bytes();
    let copy_iv = iv_src.len().min(16);
    iv[..copy_iv].copy_from_slice(&iv_src[..copy_iv]);

    if kb.len() <= 16 {
        let mut key = [0u8; 16];
        key[..kb.len()].copy_from_slice(kb);
        let Ok(dec) = Aes128CbcDec::new_from_slices(&key, &iv) else {
            return String::new();
        };
        let Ok(plain) = dec.decrypt_padded_mut::<Pkcs7>(&mut data) else {
            return String::new();
        };
        String::from_utf8_lossy(plain).to_string()
    } else {
        let mut key = [0u8; 32];
        let copy_k = kb.len().min(32);
        key[..copy_k].copy_from_slice(&kb[..copy_k]);
        let Ok(dec) = Aes256CbcDec::new_from_slices(&key, &iv) else {
            return String::new();
        };
        let Ok(plain) = dec.decrypt_padded_mut::<Pkcs7>(&mut data) else {
            return String::new();
        };
        String::from_utf8_lossy(plain).to_string()
    }
}

/// Direct AES-128/256-CBC encrypt with explicit UTF-8 key & IV (returns Base64).
pub fn encrypt_aes_cbc(plaintext: &str, key_str: &str, iv_str: &str) -> String {
    let kb = key_str.as_bytes();
    let mut iv = [0u8; 16];
    let iv_src = iv_str.as_bytes();
    let copy_iv = iv_src.len().min(16);
    iv[..copy_iv].copy_from_slice(&iv_src[..copy_iv]);

    let plain_bytes = plaintext.as_bytes();
    let mut buf = vec![0u8; plain_bytes.len() + 16];
    buf[..plain_bytes.len()].copy_from_slice(plain_bytes);

    if kb.len() <= 16 {
        let mut key = [0u8; 16];
        key[..kb.len()].copy_from_slice(kb);
        let Ok(enc) = Aes128CbcEnc::new_from_slices(&key, &iv) else {
            return String::new();
        };
        let Ok(ct) = enc.encrypt_padded_mut::<Pkcs7>(&mut buf, plain_bytes.len()) else {
            return String::new();
        };
        STANDARD.encode(ct)
    } else {
        let mut key = [0u8; 32];
        let copy_k = kb.len().min(32);
        key[..copy_k].copy_from_slice(&kb[..copy_k]);
        let Ok(enc) = Aes256CbcEnc::new_from_slices(&key, &iv) else {
            return String::new();
        };
        let Ok(ct) = enc.encrypt_padded_mut::<Pkcs7>(&mut buf, plain_bytes.len()) else {
            return String::new();
        };
        STANDARD.encode(ct)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_url_helpers_round_trip() {
        assert_eq!(b64_decode(&b64_encode("hello:world!")), "hello:world!");
        assert_eq!(url_encode("a b&c=1"), "a%20b%26c%3D1");
        assert_eq!(url_decode("a%20b+c%3D1"), "a b c=1");
    }

    #[test]
    fn unpacks_dean_edwards_packed_js() {
        let packed = "eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\\\\b'+c.toString(a)+'\\\\b','g'),k[c]);return p}('0.1(\"2\");',3,3,'console|log|ok'.split('|')))";
        assert_eq!(unpack_js(packed), r#"console.log("ok");"#);
    }

    #[test]
    fn crypto_and_aes_helpers_round_trip() {
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hmac_sha256_hex("key", "msg").len(), 64);

        let ct = encrypt_aes_cryptojs("WinStream secret!", "pass123");
        assert_eq!(decrypt_aes_cryptojs(&ct, "pass123"), "WinStream secret!");

        let raw_ct = encrypt_aes_cbc("hello aes", "i?LMTAx0Q6,:}50U", "W0;27ToaUpl_P%'c");
        assert_eq!(
            decrypt_aes_cbc(&raw_ct, "i?LMTAx0Q6,:}50U", "W0;27ToaUpl_P%'c"),
            "hello aes"
        );
    }
}
