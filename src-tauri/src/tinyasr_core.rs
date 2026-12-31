//! WAV parsing and local TinyASR inference, separate from desktop IPC.
pub fn pcm16_wav(data: &[u8]) -> Result<Vec<f32>, String> {
    let fail = || "TinyASR: требуется WAV PCM 16 кГц, mono, 16 бит.".to_string();
    if data.len() < 12 || &data[..4] != b"RIFF" || &data[8..12] != b"WAVE" { return Err(fail()); }
    let mut at = 12usize;
    let mut format = false;
    let mut pcm = None;
    while at + 8 <= data.len() {
        let len = u32::from_le_bytes(data[at+4..at+8].try_into().unwrap()) as usize;
        let start = at + 8;
        let end = start.checked_add(len).ok_or_else(fail)?;
        let chunk = data.get(start..end).ok_or_else(fail)?;
        match &data[at..at+4] {
            b"fmt " if chunk.len() >= 16 => {
                let u16at = |n| u16::from_le_bytes(chunk[n..n+2].try_into().unwrap());
                let rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
                format = u16at(0) == 1 && u16at(2) == 1 && rate == 16000 && u16at(14) == 16;
            }
            b"data" => pcm = Some(chunk),
            _ => {}
        }
        at = end.checked_add(len % 2).ok_or_else(fail)?;
    }
    let pcm = pcm.filter(|p| format && !p.is_empty() && p.len() % 2 == 0).ok_or_else(fail)?;
    Ok(pcm.chunks_exact(2).map(|x| i16::from_le_bytes([x[0],x[1]]) as f32 / 32768.0).collect())
}

pub fn recognize(models: &tinyasr::Models, pcm: &[f32], lang: &str, timestamps: bool) -> Result<String, String> {
    if !matches!(lang, "ru" | "en" | "uk") { return Err("TinyASR: выберите русский, английский или украинский язык.".into()); }
    let mut decoder = tinyasr::Transcription::new(models, lang, tinyasr::DEFAULT_BEAM)?;
    let mut text = String::new();
    let mut append = |words: Vec<tinyasr::Word>| {
        if words.is_empty() { return; }
        if timestamps {
            if !text.is_empty() { text.push('\n'); }
            let seconds = words[0].start.max(0.0) as u64;
            text.push_str(&format!("[{:02}:{:02}:{:02}] ", seconds/3600, seconds/60%60, seconds%60));
        }
        for (i, word) in words.into_iter().enumerate() {
            if !word.join && !text.is_empty() && !(timestamps && i == 0) { text.push(' '); }
            text.push_str(&word.text);
        }
    };
    for chunk in pcm.chunks(16000 * 4) {
        decoder.push(chunk);
        for words in decoder.by_ref() { append(words); }
    }
    decoder.finish();
    for words in decoder { append(words); }
    if text.trim().is_empty() { return Err("TinyASR не обнаружил речь в записи".into()); }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wav_rejects_invalid_data() {
        assert!(pcm16_wav(b"bad").is_err());
        assert!(pcm16_wav(b"RIFF\0\0\0\0WAVEdata\xff\xff\xff\xff").is_err());
    }
    #[test]
    fn wav_decodes_signed_pcm() {
        let mut wav = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x04\0\0\0".to_vec();
        wav.extend_from_slice(&[0,128,255,127]);
        assert_eq!(pcm16_wav(&wav).unwrap(), vec![-1.0, 32767.0/32768.0]);
    }
}
