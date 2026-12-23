use lofty::config::WriteOptions;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, ItemValue, Tag, TagItem, TagType};
use soulcrate_core::{
    AudioFileMetadata, AudioFormat, CoreError, CoreResult, EditableTags, MetadataStore,
    ReplayGainInfo,
};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::Path;

/// `lofty`-backed implementation of `MetadataStore` supporting `ID3v2`, Vorbis/FLAC, MP4/ALAC, and APE.
#[derive(Debug, Default, Clone, Copy)]
pub struct LoftyMetadataStore;

impl LoftyMetadataStore {
    fn map_file_type(file_type: FileType, path: &Path) -> CoreResult<AudioFormat> {
        match file_type {
            FileType::Flac => Ok(AudioFormat::Flac),
            FileType::Mpeg => Ok(AudioFormat::Mp3),
            FileType::Opus => Ok(AudioFormat::Opus),
            FileType::Vorbis => Ok(AudioFormat::OggVorbis),
            FileType::Wav => Ok(AudioFormat::Wav),
            FileType::Aiff => Ok(AudioFormat::Aiff),
            FileType::WavPack => Ok(AudioFormat::WavPack),
            FileType::Mp4 => {
                // Distinguish ALAC vs AAC if possible; default to Aac for m4a unless alac
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or_default();
                if ext.eq_ignore_ascii_case("alac") {
                    Ok(AudioFormat::Alac)
                } else {
                    Ok(AudioFormat::Aac)
                }
            }
            other => Err(CoreError::Metadata(format!(
                "unsupported audio file type {other:?} at {}",
                path.display()
            ))),
        }
    }

    fn parse_f32_tag(tag: &Tag, key: &ItemKey) -> Option<f32> {
        let raw = tag.get_string(key)?;
        let cleaned = raw
            .trim()
            .trim_end_matches("dB")
            .trim_end_matches("db")
            .trim();
        cleaned.parse::<f32>().ok()
    }

    fn parse_f32_freeform(tag: &Tag, names: &[&str]) -> Option<f32> {
        for item in tag.items() {
            if let Some(desc) = item.key().map_key(TagType::VorbisComments, false)
                && names.iter().any(|n| n.eq_ignore_ascii_case(desc))
                && let Some(val) = item.value().text()
            {
                let cleaned = val
                    .trim()
                    .trim_end_matches("dB")
                    .trim_end_matches("db")
                    .trim();
                if let Ok(parsed) = cleaned.parse::<f32>() {
                    return Some(parsed);
                }
            }
        }
        None
    }

    fn read_custom_text(tag: &Tag, names: &[&str]) -> Option<String> {
        for item in tag.items() {
            let matches = match item.key() {
                ItemKey::Unknown(k) => names.iter().any(|n| n.eq_ignore_ascii_case(k)),
                other => other
                    .map_key(TagType::VorbisComments, false)
                    .is_some_and(|desc| names.iter().any(|n| n.eq_ignore_ascii_case(desc))),
            };
            if matches && let Some(val) = item.value().text() {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
        None
    }

    fn write_custom_text(tag: &mut Tag, key: &str, value: &str) {
        if tag.tag_type() == TagType::Mp4Ilst {
            return;
        }
        tag.retain(|item| match item.key() {
            ItemKey::Unknown(k) => !k.eq_ignore_ascii_case(key),
            _ => true,
        });
        tag.insert_unchecked(TagItem::new(
            ItemKey::Unknown(key.to_string()),
            ItemValue::Text(value.to_string()),
        ));
    }

    fn read_replay_gain(tag: &Tag) -> ReplayGainInfo {
        ReplayGainInfo {
            track_gain_db: Self::parse_f32_tag(tag, &ItemKey::ReplayGainTrackGain)
                .or_else(|| Self::parse_f32_freeform(tag, &["REPLAYGAIN_TRACK_GAIN"])),
            track_peak: Self::parse_f32_tag(tag, &ItemKey::ReplayGainTrackPeak)
                .or_else(|| Self::parse_f32_freeform(tag, &["REPLAYGAIN_TRACK_PEAK"])),
            album_gain_db: Self::parse_f32_tag(tag, &ItemKey::ReplayGainAlbumGain)
                .or_else(|| Self::parse_f32_freeform(tag, &["REPLAYGAIN_ALBUM_GAIN"])),
            album_peak: Self::parse_f32_tag(tag, &ItemKey::ReplayGainAlbumPeak)
                .or_else(|| Self::parse_f32_freeform(tag, &["REPLAYGAIN_ALBUM_PEAK"])),
        }
    }

    fn canonical_key_name(key: &ItemKey) -> String {
        match key {
            ItemKey::Unknown(k) => k.clone(),
            other => other
                .map_key(TagType::VorbisComments, false)
                .map_or_else(|| format!("{other:?}"), str::to_owned),
        }
    }

    fn standard_item_key(name: &str) -> Option<ItemKey> {
        match name.trim().to_ascii_uppercase().as_str() {
            "TITLE" => Some(ItemKey::TrackTitle),
            "ARTIST" => Some(ItemKey::TrackArtist),
            "ALBUMARTIST" | "ALBUM_ARTIST" => Some(ItemKey::AlbumArtist),
            "ALBUM" => Some(ItemKey::AlbumTitle),
            "YEAR" | "DATE" => Some(ItemKey::Year),
            "TRACK" | "TRACKNUMBER" => Some(ItemKey::TrackNumber),
            "TRACKTOTAL" | "TOTALTRACKS" => Some(ItemKey::TrackTotal),
            "DISC" | "DISCNUMBER" => Some(ItemKey::DiscNumber),
            "DISCTOTAL" | "TOTALDISCS" => Some(ItemKey::DiscTotal),
            "GENRE" => Some(ItemKey::Genre),
            "PUBLISHER" | "ORGANIZATION" | "LABEL" => Some(ItemKey::Label),
            "CATALOGNUMBER" | "CATALOG #" => Some(ItemKey::CatalogNumber),
            "COMMENT" => Some(ItemKey::Comment),
            "COMPOSER" => Some(ItemKey::Composer),
            "ISRC" => Some(ItemKey::Isrc),
            "BPM" => Some(ItemKey::Bpm),
            "LYRICS" | "UNSYNCEDLYRICS" => Some(ItemKey::Lyrics),
            _ => None,
        }
    }

    fn ensure_primary_tag(tagged_file: &mut lofty::file::TaggedFile) -> &mut Tag {
        let primary_type = tagged_file.primary_tag_type();
        if tagged_file.tag(primary_type).is_none() {
            tagged_file.insert_tag(Tag::new(primary_type));
        }
        // Safe because we just inserted it if missing
        tagged_file
            .tag_mut(primary_type)
            .unwrap_or_else(|| unreachable!("primary tag was just inserted"))
    }
}

impl MetadataStore for LoftyMetadataStore {
    #[allow(clippy::too_many_lines)]
    fn read_track_metadata(&self, path: &Path) -> CoreResult<AudioFileMetadata> {
        let tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let format = Self::map_file_type(tagged_file.file_type(), path)?;
        let props = tagged_file.properties();
        let tag = tagged_file
            .primary_tag()
            .or_else(|| tagged_file.first_tag());

        let (
            title,
            artist,
            album_artist,
            album,
            year,
            track_number,
            total_tracks,
            disc_number,
            total_discs,
            genre,
            style,
            label,
            catalog_number,
            country,
            discogs_release_id,
            discogs_format,
            replay_gain,
            has_cover_art,
        ) = if let Some(t) = tag {
            (
                t.title().map(std::borrow::Cow::into_owned),
                t.artist().map(std::borrow::Cow::into_owned),
                t.get_string(&ItemKey::AlbumArtist).map(str::to_owned),
                t.album().map(std::borrow::Cow::into_owned),
                t.year().and_then(|y| i32::try_from(y).ok()),
                t.track(),
                t.track_total(),
                t.disk(),
                t.disk_total(),
                t.genre().map(std::borrow::Cow::into_owned),
                Self::read_custom_text(t, &["Style", "STYLE"]),
                t.get_string(&ItemKey::Label).map(str::to_owned),
                t.get_string(&ItemKey::CatalogNumber)
                    .map(str::to_owned)
                    .or_else(|| Self::read_custom_text(t, &["CATALOG #", "CATALOGNUMBER"])),
                Self::read_custom_text(t, &["COUNTRY", "RELEASECOUNTRY"]),
                Self::read_custom_text(t, &["DISCOGS_RELEASE_ID"])
                    .and_then(|s| s.parse::<i64>().ok()),
                Self::read_custom_text(t, &["DISCOGS_FORMAT", "discogs_mediatype"]),
                Self::read_replay_gain(t),
                !t.pictures().is_empty(),
            )
        } else {
            (
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                ReplayGainInfo::default(),
                false,
            )
        };

        let duration_ms = u64::try_from(props.duration().as_millis()).unwrap_or(u64::MAX);

        Ok(AudioFileMetadata {
            title,
            artist,
            album_artist,
            album,
            year,
            track_number,
            total_tracks,
            disc_number,
            total_discs,
            genre,
            style,
            label,
            catalog_number,
            country,
            discogs_release_id,
            discogs_format,
            duration_ms,
            sample_rate_hz: props.sample_rate().unwrap_or(44100),
            bit_depth: props.bit_depth(),
            bitrate_kbps: props.audio_bitrate(),
            channels: props.channels().unwrap_or(2),
            format,
            replay_gain,
            has_cover_art,
        })
    }

    fn write_track_metadata(&self, path: &Path, tags: &EditableTags) -> CoreResult<()> {
        let mut tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let tag = Self::ensure_primary_tag(&mut tagged_file);

        if let Some(ref title) = tags.title {
            tag.set_title(title.clone());
        }
        if let Some(ref artist) = tags.artist {
            tag.set_artist(artist.clone());
        }
        if let Some(ref album_artist) = tags.album_artist {
            tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
        }
        if let Some(ref album) = tags.album {
            tag.set_album(album.clone());
        }
        if let Some(year) = tags.year
            && let Ok(y) = u32::try_from(year)
        {
            tag.set_year(y);
        }
        if let Some(track) = tags.track_number {
            tag.set_track(track);
        }
        if let Some(total) = tags.total_tracks {
            tag.set_track_total(total);
        }
        if let Some(disc) = tags.disc_number {
            tag.set_disk(disc);
        }
        if let Some(total_discs) = tags.total_discs {
            tag.set_disk_total(total_discs);
        }
        if let Some(ref genre) = tags.genre {
            tag.set_genre(genre.clone());
        }
        if let Some(ref style) = tags.style {
            Self::write_custom_text(tag, "Style", style);
        }
        if let Some(ref label) = tags.label {
            tag.insert_text(ItemKey::Label, label.clone());
        }
        if let Some(ref cat) = tags.catalog_number {
            tag.insert_text(ItemKey::CatalogNumber, cat.clone());
        }
        if let Some(ref country) = tags.country {
            Self::write_custom_text(tag, "COUNTRY", country);
        }
        if let Some(release_id) = tags.discogs_release_id {
            Self::write_custom_text(tag, "DISCOGS_RELEASE_ID", &release_id.to_string());
        }
        if let Some(ref fmt) = tags.discogs_format {
            Self::write_custom_text(tag, "DISCOGS_FORMAT", fmt);
        }
        if let Some(ref rg) = tags.replay_gain {
            if let Some(tg) = rg.track_gain_db {
                tag.insert_text(ItemKey::ReplayGainTrackGain, format!("{tg:.2} dB"));
            }
            if let Some(tp) = rg.track_peak {
                tag.insert_text(ItemKey::ReplayGainTrackPeak, format!("{tp:.6}"));
            }
            if let Some(ag) = rg.album_gain_db {
                tag.insert_text(ItemKey::ReplayGainAlbumGain, format!("{ag:.2} dB"));
            }
            if let Some(ap) = rg.album_peak {
                tag.insert_text(ItemKey::ReplayGainAlbumPeak, format!("{ap:.6}"));
            }
        }

        tagged_file
            .save_to_path(path, WriteOptions::default())
            .map_err(|e| CoreError::Metadata(format!("save {}: {e}", path.display())))?;

        Ok(())
    }

    fn embed_cover_art(&self, path: &Path, image_bytes: &[u8], _mime: &str) -> CoreResult<()> {
        let mut tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let mut cursor = Cursor::new(image_bytes);
        let mut picture = Picture::from_reader(&mut cursor)
            .map_err(|e| CoreError::Metadata(format!("decode cover art: {e}")))?;
        picture.set_pic_type(PictureType::CoverFront);

        let tag = Self::ensure_primary_tag(&mut tagged_file);
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(picture);

        tagged_file
            .save_to_path(path, WriteOptions::default())
            .map_err(|e| CoreError::Metadata(format!("save cover {}: {e}", path.display())))?;

        Ok(())
    }

    fn read_extended_tags(&self, path: &Path) -> CoreResult<BTreeMap<String, Vec<String>>> {
        let tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let Some(tag) = tagged_file
            .primary_tag()
            .or_else(|| tagged_file.first_tag())
        else {
            return Ok(map);
        };

        for item in tag.items() {
            if let Some(val) = item.value().text() {
                let key = Self::canonical_key_name(item.key());
                let entry = map.entry(key).or_default();
                let val_owned = val.to_string();
                if !entry.contains(&val_owned) {
                    entry.push(val_owned);
                }
            }
        }

        // Ensure standard accessors are represented if present
        let mut push_if_missing = |key: &str, opt: Option<String>| {
            if let Some(val) = opt
                && !val.trim().is_empty()
            {
                let entry = map.entry(key.to_string()).or_default();
                if !entry.contains(&val) {
                    entry.push(val);
                }
            }
        };
        push_if_missing("TITLE", tag.title().map(std::borrow::Cow::into_owned));
        push_if_missing("ARTIST", tag.artist().map(std::borrow::Cow::into_owned));
        push_if_missing("ALBUM", tag.album().map(std::borrow::Cow::into_owned));
        push_if_missing("GENRE", tag.genre().map(std::borrow::Cow::into_owned));
        push_if_missing("DATE", tag.year().map(|y| y.to_string()));
        push_if_missing("TRACKNUMBER", tag.track().map(|t| t.to_string()));
        push_if_missing("DISCNUMBER", tag.disk().map(|d| d.to_string()));

        Ok(map)
    }

    fn apply_tag_patch(
        &self,
        path: &Path,
        set_fields: &BTreeMap<String, String>,
        remove_fields: &[String],
    ) -> CoreResult<()> {
        let mut tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let tag = Self::ensure_primary_tag(&mut tagged_file);

        for key in remove_fields {
            if let Some(ik) = Self::standard_item_key(key) {
                tag.remove_key(&ik);
            }
            tag.retain(|item| match item.key() {
                ItemKey::Unknown(k) => !k.eq_ignore_ascii_case(key),
                _ => true,
            });
        }

        for (key, value) in set_fields {
            let upper = key.trim().to_ascii_uppercase();
            match upper.as_str() {
                "YEAR" | "DATE" => {
                    if let Ok(y) = value.trim().parse::<u32>() {
                        tag.set_year(y);
                    } else {
                        tag.insert_text(ItemKey::Year, value.clone());
                    }
                }
                "TRACK" | "TRACKNUMBER" => {
                    if let Ok(t) = value.trim().parse::<u32>() {
                        tag.set_track(t);
                    } else {
                        tag.insert_text(ItemKey::TrackNumber, value.clone());
                    }
                }
                "TRACKTOTAL" | "TOTALTRACKS" => {
                    if let Ok(t) = value.trim().parse::<u32>() {
                        tag.set_track_total(t);
                    } else {
                        tag.insert_text(ItemKey::TrackTotal, value.clone());
                    }
                }
                "DISC" | "DISCNUMBER" => {
                    if let Ok(d) = value.trim().parse::<u32>() {
                        tag.set_disk(d);
                    } else {
                        tag.insert_text(ItemKey::DiscNumber, value.clone());
                    }
                }
                "DISCTOTAL" | "TOTALDISCS" => {
                    if let Ok(d) = value.trim().parse::<u32>() {
                        tag.set_disk_total(d);
                    } else {
                        tag.insert_text(ItemKey::DiscTotal, value.clone());
                    }
                }
                _ => {
                    if let Some(ik) = Self::standard_item_key(key) {
                        tag.insert_text(ik, value.clone());
                    } else {
                        Self::write_custom_text(tag, key, value);
                    }
                }
            }
        }

        tagged_file
            .save_to_path(path, WriteOptions::default())
            .map_err(|e| CoreError::Metadata(format!("save patch {}: {e}", path.display())))?;

        Ok(())
    }

    fn read_cover_art(&self, path: &Path) -> CoreResult<Option<(Vec<u8>, String)>> {
        let tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let Some(tag) = tagged_file
            .primary_tag()
            .or_else(|| tagged_file.first_tag())
        else {
            return Ok(None);
        };

        let pic = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| tag.pictures().first());

        let Some(picture) = pic else {
            return Ok(None);
        };

        let mime = picture
            .mime_type()
            .map_or("image/jpeg", lofty::picture::MimeType::as_str)
            .to_string();

        Ok(Some((picture.data().to_vec(), mime)))
    }

    fn remove_cover_art(&self, path: &Path) -> CoreResult<()> {
        let mut tagged_file = Probe::open(path)
            .map_err(|e| CoreError::Metadata(format!("open {}: {e}", path.display())))?
            .read()
            .map_err(|e| CoreError::Metadata(format!("read {}: {e}", path.display())))?;

        let tag = Self::ensure_primary_tag(&mut tagged_file);
        while !tag.pictures().is_empty() {
            let _ = tag.remove_picture(0);
        }

        tagged_file
            .save_to_path(path, WriteOptions::default())
            .map_err(|e| CoreError::Metadata(format!("remove cover {}: {e}", path.display())))?;

        Ok(())
    }
}
