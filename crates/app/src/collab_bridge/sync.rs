//! Rebase de edições locais sobre o texto atual da sala (lógica pura, testável headless).
//!
//! A UI informa `base` (texto que o editor tinha) e `next` (texto novo). O patch mínimo
//! `base -> next` é aplicado ao `Y.Text` em offsets de bytes; se a sala já recebeu edições
//! remotas que o editor ainda não viu, os offsets são remapeados por um diff de caracteres
//! `base -> atual`, preservando as edições remotas em vez de revertê-las.

use std::time::{Duration, Instant};

use collab::constants::ORIGIN_LOCAL;
use collab::{CollabDoc, normalize_eol};
use similar::{Algorithm, ChangeTag, TextDiff};

use crate::constants::COLLAB_REBASE_DIFF_TIMEOUT_MS;

/// Menor substituição `base[start..end] -> insert` que transforma `base` em `next` (offsets em
/// bytes, sempre em fronteiras de caractere). `None` quando os textos são iguais.
pub(crate) fn minimal_patch<'a>(base: &str, next: &'a str) -> Option<(usize, usize, &'a str)> {
    if base == next {
        return None;
    }
    let prefix: usize = base
        .chars()
        .zip(next.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let suffix: usize = base[prefix..]
        .chars()
        .rev()
        .zip(next[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    Some((
        prefix,
        base.len() - suffix,
        &next[prefix..next.len() - suffix],
    ))
}

/// Mapeia o intervalo `[start, end)` de `base` para `current`. Posições em trechos iguais andam
/// junto com o texto; posições dentro de um trecho removido remotamente caem no ponto da remoção.
///
/// `None` quando o diff estoura [`COLLAB_REBASE_DIFF_TIMEOUT_MS`]: o diff grosseiro que o
/// `similar` devolve após o prazo colocaria o patch no lugar errado.
pub(crate) fn rebase_range(
    base: &str,
    current: &str,
    start: usize,
    end: usize,
) -> Option<(usize, usize)> {
    let deadline = Instant::now() + Duration::from_millis(COLLAB_REBASE_DIFF_TIMEOUT_MS);
    rebase_range_until(base, current, start, end, deadline)
}

/// [`rebase_range`] com prazo explícito (testável).
pub(crate) fn rebase_range_until(
    base: &str,
    current: &str,
    start: usize,
    end: usize,
    deadline: Instant,
) -> Option<(usize, usize)> {
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .deadline(deadline)
        .diff_chars(base, current);
    if Instant::now() >= deadline {
        return None;
    }
    let (mut old, mut new) = (0usize, 0usize);
    let (mut mapped_start, mut mapped_end) = (None, None);
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        let tag = change.tag();
        if tag == ChangeTag::Insert {
            new += len;
            continue;
        }
        let map = |p: usize| {
            (p >= old && p < old + len).then(|| {
                if tag == ChangeTag::Equal {
                    new + (p - old)
                } else {
                    new
                }
            })
        };
        mapped_start = mapped_start.or_else(|| map(start));
        mapped_end = mapped_end.or_else(|| map(end));
        old += len;
        if tag == ChangeTag::Equal {
            new += len;
        }
    }
    let s = mapped_start.unwrap_or(current.len());
    let e = mapped_end.unwrap_or(current.len()).max(s);
    Some((s, e))
}

/// Aplica ao documento da sala a edição local `base -> next` e devolve o update Yjs a difundir.
/// `None` quando não há mudança.
///
/// O EOL é normalizado para LF antes (o `Y.Text` da sala é sempre LF). Se o rebase sobre edições
/// remotas estourar o prazo, o texto local inteiro é reconciliado por diff de linhas
/// (`sync_external_source`) contra o estado atual em vez de arriscar o patch em lugar errado.
pub(crate) fn apply_local_edit(doc: &CollabDoc, base: &str, next: &str) -> Option<Vec<u8>> {
    let base = normalize_eol(base);
    let next = normalize_eol(next);
    let (start, end, insert) = minimal_patch(&base, &next)?;
    let current = doc.dbml_text();
    let range = if current == *base {
        Some((start, end))
    } else {
        rebase_range(&base, &current, start, end)
    };
    if let Some((s, e)) = range {
        return Some(doc.apply_text_patch(s, e, insert, ORIGIN_LOCAL));
    }
    tracing::warn!("Collab rebase diff timed out; reconciling full local text by lines");
    doc.sync_external_source(&next)
}
