use crate::format_expr::evaluate_format;
use regex::{Regex, RegexBuilder};
use soulcrate_core::{
    ActionPreviewItem, ActionPreviewResponse, CaseMode, CoreError, CoreResult, TagAction,
    TrackTagRecord,
};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

fn title_case(input: &str, lowercase_rest: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut new_word = true;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            if new_word {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
                new_word = false;
            } else if lowercase_rest {
                for low in ch.to_lowercase() {
                    out.push(low);
                }
            } else {
                out.push(ch);
            }
        } else {
            new_word = true;
            out.push(ch);
        }
    }
    out
}

fn apply_case(val: &str, mode: CaseMode) -> String {
    match mode {
        CaseMode::Upper => val.to_uppercase(),
        CaseMode::Lower => val.to_lowercase(),
        CaseMode::Title => title_case(val, true),
        CaseMode::TitlePreserveUpper => title_case(val, false),
    }
}

fn target_keys(field: &str, map: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    if field.trim().eq_ignore_ascii_case("_ALL") {
        map.keys().cloned().collect()
    } else {
        let matched: Vec<String> = map
            .keys()
            .filter(|k| k.eq_ignore_ascii_case(field.trim()))
            .cloned()
            .collect();
        if matched.is_empty() {
            vec![field.trim().to_string()]
        } else {
            matched
        }
    }
}

fn replace_case_insensitive(haystack: &str, from: &str, to: &str) -> CoreResult<String> {
    if from.is_empty() {
        return Ok(haystack.to_string());
    }
    let re = RegexBuilder::new(&regex::escape(from))
        .case_insensitive(true)
        .build()
        .map_err(|e| CoreError::InvalidInput(format!("replace regex failed: {e}")))?;
    Ok(re.replace_all(haystack, regex::NoExpand(to)).into_owned())
}

/// Evaluates a sequence of `TagAction`s against `files` and returns a per-file diff preview.
#[allow(clippy::too_many_lines)]
pub fn preview_actions(
    files: &[TrackTagRecord],
    actions: &[TagAction],
) -> CoreResult<ActionPreviewResponse> {
    let mut workings: Vec<TrackTagRecord> = files.to_vec();

    // Precompute directory totals for AutoNumber reset_per_dir
    let mut dir_totals: HashMap<PathBuf, usize> = HashMap::new();
    for rec in &workings {
        let dir = rec
            .file_path
            .parent()
            .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf);
        *dir_totals.entry(dir).or_insert(0) += 1;
    }

    for action in actions {
        match action {
            TagAction::CaseConversion { field, mode } => {
                for w in &mut workings {
                    for key in target_keys(field, &w.extended_tags) {
                        if let Some(vals) = w.extended_tags.get_mut(&key) {
                            for v in vals.iter_mut() {
                                *v = apply_case(v, *mode);
                            }
                        }
                    }
                }
            }
            TagAction::Replace {
                field,
                from,
                to,
                case_sensitive,
            } => {
                for w in &mut workings {
                    for key in target_keys(field, &w.extended_tags) {
                        if let Some(vals) = w.extended_tags.get_mut(&key) {
                            for v in vals.iter_mut() {
                                *v = if *case_sensitive {
                                    v.replace(from, to)
                                } else {
                                    replace_case_insensitive(v, from, to)?
                                };
                            }
                        }
                    }
                }
            }
            TagAction::RegexReplace {
                field,
                pattern,
                replacement,
            } => {
                let re = Regex::new(pattern).map_err(|e| {
                    CoreError::InvalidInput(format!("invalid regex in RegexReplace: {e}"))
                })?;
                for w in &mut workings {
                    for key in target_keys(field, &w.extended_tags) {
                        if let Some(vals) = w.extended_tags.get_mut(&key) {
                            for v in vals.iter_mut() {
                                *v = re.replace_all(v, replacement.as_str()).into_owned();
                            }
                        }
                    }
                }
            }
            TagAction::FormatValue {
                field,
                format_string,
            } => {
                let target = field.trim().to_string();
                for w in &mut workings {
                    let evaluated = evaluate_format(format_string, w)?;
                    w.extended_tags.insert(target.clone(), vec![evaluated]);
                }
            }
            TagAction::RemoveFields { fields } => {
                for w in &mut workings {
                    w.extended_tags
                        .retain(|k, _| !fields.iter().any(|f| f.trim().eq_ignore_ascii_case(k)));
                }
            }
            TagAction::RemoveFieldsExcept { keep_fields } => {
                for w in &mut workings {
                    w.extended_tags.retain(|k, _| {
                        keep_fields.iter().any(|f| f.trim().eq_ignore_ascii_case(k))
                    });
                }
            }
            TagAction::AutoNumber {
                start_track,
                pad_width,
                save_total_tracks,
                reset_per_dir,
                disc_number,
                total_discs,
            } => {
                let mut per_dir_counter: HashMap<PathBuf, u32> = HashMap::new();
                let mut global_counter = *start_track;
                let global_total = workings.len();
                let width = (*pad_width).max(1);

                for w in &mut workings {
                    let dir = w
                        .file_path
                        .parent()
                        .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf);
                    let (track_num, total_for_file) = if *reset_per_dir {
                        let entry = per_dir_counter.entry(dir.clone()).or_insert(*start_track);
                        let current = *entry;
                        *entry += 1;
                        let tot = dir_totals.get(&dir).copied().unwrap_or(1);
                        (current, tot)
                    } else {
                        let current = global_counter;
                        global_counter += 1;
                        (current, global_total)
                    };

                    w.extended_tags.insert(
                        "TRACKNUMBER".to_string(),
                        vec![format!("{track_num:0width$}")],
                    );
                    if *save_total_tracks {
                        w.extended_tags
                            .insert("TRACKTOTAL".to_string(), vec![total_for_file.to_string()]);
                    }
                    if let Some(d) = disc_number {
                        w.extended_tags
                            .insert("DISCNUMBER".to_string(), vec![d.to_string()]);
                    }
                    if let Some(td) = total_discs {
                        w.extended_tags
                            .insert("DISCTOTAL".to_string(), vec![td.to_string()]);
                    }
                }
            }
        }
    }

    let mut items = Vec::with_capacity(files.len());
    for (orig, final_rec) in files.iter().zip(workings) {
        let mut set_fields = BTreeMap::new();
        let mut remove_fields = Vec::new();

        for (k, new_vals) in &final_rec.extended_tags {
            let new_joined = new_vals.join("; ");
            let orig_joined = orig
                .extended_tags
                .get(k)
                .map(|v| v.join("; "))
                .unwrap_or_default();
            if new_joined != orig_joined {
                set_fields.insert(k.clone(), new_joined);
            }
        }
        for k in orig.extended_tags.keys() {
            if !final_rec.extended_tags.contains_key(k) {
                remove_fields.push(k.clone());
            }
        }

        items.push(ActionPreviewItem {
            file_path: orig.file_path.clone(),
            set_fields,
            remove_fields,
        });
    }

    Ok(ActionPreviewResponse {
        plan_id: uuid::Uuid::nil(),
        items,
    })
}
