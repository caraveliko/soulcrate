use crate::pool::SqliteDb;
use chrono::Utc;
use soulcrate_core::{
    CoreError, CoreResult, SoulseekChatMessage, SoulseekContact, SoulseekRoom, SoulseekRoomMessage,
    SoulseekRoomSummary, SoulseekRoomUser, SoulseekUpload, UploadStatus,
};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use std::collections::HashMap;

use super::helpers::{db_err, fmt_dt, parse_dt, parse_opt_dt};

fn soulseek_username_key(username: &str) -> String {
    username.trim().to_ascii_lowercase()
}

fn row_to_soulseek_contact(row: &SqliteRow) -> CoreResult<SoulseekContact> {
    let added_str: String = row.try_get("added_at").map_err(db_err)?;
    let seen_str: Option<String> = row.try_get("last_seen_at").map_err(db_err)?;
    let status: i64 = row.try_get("status").map_err(db_err)?;
    let privileged: i64 = row.try_get("privileged").map_err(db_err)?;
    let avg_speed_bps: i64 = row.try_get("avg_speed_bps").map_err(db_err)?;
    let shared_files: i64 = row.try_get("shared_files").map_err(db_err)?;
    let shared_folders: i64 = row.try_get("shared_folders").map_err(db_err)?;
    Ok(SoulseekContact {
        username: row.try_get("display_name").map_err(db_err)?,
        status: u32::try_from(status).unwrap_or(0),
        privileged: privileged != 0,
        avg_speed_bps: u32::try_from(avg_speed_bps).unwrap_or(0),
        shared_files: u32::try_from(shared_files).unwrap_or(0),
        shared_folders: u32::try_from(shared_folders).unwrap_or(0),
        added_at: parse_dt(&added_str)?,
        last_seen_at: parse_opt_dt(seen_str)?,
    })
}

/// Soulseek social persistence: added-users (notify) list and private chat history.
impl SqliteDb {
    pub async fn add_soulseek_contact(&self, username: &str) -> CoreResult<SoulseekContact> {
        let display = username.trim();
        if display.is_empty() {
            return Err(CoreError::InvalidInput(
                "Soulseek username cannot be empty".to_string(),
            ));
        }
        let key = soulseek_username_key(display);
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "INSERT OR IGNORE INTO soulseek_contacts (username_key, display_name, added_at) \
             VALUES (?1, ?2, ?3)",
        )
        .bind(&key)
        .bind(display)
        .bind(&now)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        self.find_soulseek_contact(display)
            .await?
            .ok_or_else(|| CoreError::Database("contact insert failed".to_string()))
    }

    pub async fn find_soulseek_contact(
        &self,
        username: &str,
    ) -> CoreResult<Option<SoulseekContact>> {
        let key = soulseek_username_key(username);
        let row = sqlx::query("SELECT * FROM soulseek_contacts WHERE username_key = ?1")
            .bind(&key)
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        row.as_ref().map(row_to_soulseek_contact).transpose()
    }

    pub async fn remove_soulseek_contact(&self, username: &str) -> CoreResult<()> {
        let key = soulseek_username_key(username);
        sqlx::query("DELETE FROM soulseek_contacts WHERE username_key = ?1")
            .bind(&key)
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_soulseek_contacts(&self) -> CoreResult<Vec<SoulseekContact>> {
        let rows = sqlx::query(
            "SELECT * FROM soulseek_contacts ORDER BY status DESC, display_name COLLATE NOCASE ASC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        rows.iter().map(row_to_soulseek_contact).collect()
    }

    /// Updates presence/stats fields of an existing contact (unknown users are ignored and
    /// `None` is returned). Only the provided fields are modified.
    #[allow(clippy::too_many_arguments)]
    pub async fn apply_soulseek_contact_update(
        &self,
        username: &str,
        status: Option<u32>,
        privileged: Option<bool>,
        avg_speed_bps: Option<u32>,
        shared_files: Option<u32>,
        shared_folders: Option<u32>,
    ) -> CoreResult<Option<SoulseekContact>> {
        let key = soulseek_username_key(username);
        if self.find_soulseek_contact(&key).await?.is_none() {
            return Ok(None);
        }
        let now = fmt_dt(Utc::now());
        let status_i = status.map(i64::from);
        let privileged_i = privileged.map(i64::from);
        let speed_i = avg_speed_bps.map(i64::from);
        let files_i = shared_files.map(i64::from);
        let folders_i = shared_folders.map(i64::from);
        sqlx::query(
            "UPDATE soulseek_contacts SET \
                status = COALESCE(?2, status), \
                privileged = COALESCE(?3, privileged), \
                avg_speed_bps = COALESCE(?4, avg_speed_bps), \
                shared_files = COALESCE(?5, shared_files), \
                shared_folders = COALESCE(?6, shared_folders), \
                last_seen_at = CASE WHEN COALESCE(?2, status) > 0 THEN ?7 ELSE last_seen_at END \
             WHERE username_key = ?1",
        )
        .bind(&key)
        .bind(status_i)
        .bind(privileged_i)
        .bind(speed_i)
        .bind(files_i)
        .bind(folders_i)
        .bind(&now)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        self.find_soulseek_contact(&key).await
    }

    /// Stores a chat message. Returns `None` when the `server_message_id` was already
    /// stored (server re-sends unacknowledged messages).
    pub async fn insert_soulseek_chat_message(
        &self,
        username: &str,
        direction: &str,
        message: &str,
        server_message_id: Option<u32>,
    ) -> CoreResult<Option<SoulseekChatMessage>> {
        let display = username.trim();
        if display.is_empty() || message.is_empty() {
            return Err(CoreError::InvalidInput(
                "chat message requires a username and text".to_string(),
            ));
        }
        if !matches!(direction, "in" | "out") {
            return Err(CoreError::InvalidInput(format!(
                "invalid chat direction '{direction}'"
            )));
        }
        let key = soulseek_username_key(display);
        let sent_at = Utc::now();
        let server_id = server_message_id.map(i64::from);
        let result = sqlx::query(
            "INSERT OR IGNORE INTO soulseek_chat_messages \
                (username_key, display_name, direction, message, server_message_id, sent_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(&key)
        .bind(display)
        .bind(direction)
        .bind(message)
        .bind(server_id)
        .bind(fmt_dt(sent_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        if result.rows_affected() == 0 {
            return Ok(None);
        }
        Ok(Some(SoulseekChatMessage {
            id: result.last_insert_rowid(),
            username: display.to_string(),
            direction: direction.to_string(),
            message: message.to_string(),
            timestamp: sent_at,
        }))
    }

    /// Returns the most recent `limit` chat messages with `username`, oldest first.
    pub async fn list_soulseek_chat_messages(
        &self,
        username: &str,
        limit: u32,
    ) -> CoreResult<Vec<SoulseekChatMessage>> {
        let key = soulseek_username_key(username);
        let limit = i64::from(limit.clamp(1, 500));
        let rows = sqlx::query(
            "SELECT * FROM soulseek_chat_messages WHERE username_key = ?1 \
             ORDER BY id DESC LIMIT ?2",
        )
        .bind(&key)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut messages = Vec::with_capacity(rows.len());
        for row in &rows {
            let sent_str: String = row.try_get("sent_at").map_err(db_err)?;
            messages.push(SoulseekChatMessage {
                id: row.try_get("id").map_err(db_err)?,
                username: row.try_get("display_name").map_err(db_err)?,
                direction: row.try_get("direction").map_err(db_err)?,
                message: row.try_get("message").map_err(db_err)?,
                timestamp: parse_dt(&sent_str)?,
            });
        }
        messages.reverse();
        Ok(messages)
    }
}

fn row_to_soulseek_upload(row: &SqliteRow) -> CoreResult<SoulseekUpload> {
    let started_str: String = row.try_get("started_at").map_err(db_err)?;
    let updated_str: String = row.try_get("updated_at").map_err(db_err)?;
    let status_str: String = row.try_get("status").map_err(db_err)?;
    let total_bytes: i64 = row.try_get("total_bytes").map_err(db_err)?;
    let uploaded_bytes: i64 = row.try_get("uploaded_bytes").map_err(db_err)?;
    Ok(SoulseekUpload {
        id: row.try_get("id").map_err(db_err)?,
        username: row.try_get("display_name").map_err(db_err)?,
        remote_path: row.try_get("virtual_path").map_err(db_err)?,
        total_bytes: u64::try_from(total_bytes).unwrap_or(0),
        uploaded_bytes: u64::try_from(uploaded_bytes).unwrap_or(0),
        status: UploadStatus::from_str_lossy(&status_str).unwrap_or(UploadStatus::Failed),
        error_message: row.try_get("error_message").map_err(db_err)?,
        started_at: parse_dt(&started_str)?,
        updated_at: parse_dt(&updated_str)?,
    })
}

fn row_to_soulseek_room_user(row: &SqliteRow) -> CoreResult<SoulseekRoomUser> {
    let status: i64 = row.try_get("status").map_err(db_err)?;
    let upload_speed: i64 = row.try_get("upload_speed").map_err(db_err)?;
    let shared_files: i64 = row.try_get("shared_files").map_err(db_err)?;
    let shared_folders: i64 = row.try_get("shared_folders").map_err(db_err)?;
    let slots_full: i64 = row.try_get("slots_full").map_err(db_err)?;
    Ok(SoulseekRoomUser {
        username: row.try_get("display_name").map_err(db_err)?,
        status: u32::try_from(status).unwrap_or(0),
        upload_speed: u32::try_from(upload_speed).unwrap_or(0),
        shared_files: u32::try_from(shared_files).unwrap_or(0),
        shared_folders: u32::try_from(shared_folders).unwrap_or(0),
        slots_full: slots_full != 0,
        country_code: row.try_get("country_code").map_err(db_err)?,
    })
}

/// Soulseek upload history and chat-room persistence.
impl SqliteDb {
    pub async fn create_soulseek_upload(
        &self,
        username: &str,
        virtual_path: &str,
        total_bytes: u64,
    ) -> CoreResult<SoulseekUpload> {
        let display = username.trim();
        let key = soulseek_username_key(display);
        let now = Utc::now();
        let total = i64::try_from(total_bytes).unwrap_or(i64::MAX);
        let result = sqlx::query(
            "INSERT INTO soulseek_uploads \
                (username_key, display_name, virtual_path, total_bytes, uploaded_bytes, status, started_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?6)",
        )
        .bind(&key)
        .bind(display)
        .bind(virtual_path)
        .bind(total)
        .bind(UploadStatus::Queued.as_str())
        .bind(fmt_dt(now))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        let id = result.last_insert_rowid();
        self.find_soulseek_upload(id).await?.ok_or_else(|| {
            CoreError::Database("failed to load newly created upload row".to_string())
        })
    }

    pub async fn find_soulseek_upload(&self, id: i64) -> CoreResult<Option<SoulseekUpload>> {
        let row = sqlx::query("SELECT * FROM soulseek_uploads WHERE id = ?1")
            .bind(id)
            .fetch_optional(self.pool())
            .await
            .map_err(db_err)?;
        row.as_ref().map(row_to_soulseek_upload).transpose()
    }

    pub async fn update_soulseek_upload(
        &self,
        id: i64,
        status: UploadStatus,
        uploaded_bytes: u64,
        error_message: Option<&str>,
    ) -> CoreResult<()> {
        let uploaded = i64::try_from(uploaded_bytes).unwrap_or(i64::MAX);
        sqlx::query(
            "UPDATE soulseek_uploads SET status = ?2, uploaded_bytes = ?3, \
                error_message = ?4, updated_at = ?5 WHERE id = ?1",
        )
        .bind(id)
        .bind(status.as_str())
        .bind(uploaded)
        .bind(error_message)
        .bind(fmt_dt(Utc::now()))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_soulseek_uploads(&self, limit: u32) -> CoreResult<Vec<SoulseekUpload>> {
        let limit = i64::from(limit.clamp(1, 500));
        let rows = sqlx::query("SELECT * FROM soulseek_uploads ORDER BY id DESC LIMIT ?1")
            .bind(limit)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
        rows.iter().map(row_to_soulseek_upload).collect()
    }

    /// Marks a room as joined (without touching its user list).
    pub async fn add_soulseek_room(&self, room: &str) -> CoreResult<()> {
        let display = room.trim();
        if display.is_empty() {
            return Err(CoreError::InvalidInput(
                "room name cannot be empty".to_string(),
            ));
        }
        let key = soulseek_username_key(display);
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "INSERT OR IGNORE INTO soulseek_rooms (name_key, display_name, joined_at) \
             VALUES (?1, ?2, ?3)",
        )
        .bind(&key)
        .bind(display)
        .bind(&now)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn remove_soulseek_room(&self, room: &str) -> CoreResult<()> {
        let key = soulseek_username_key(room);
        sqlx::query("DELETE FROM soulseek_rooms WHERE name_key = ?1")
            .bind(&key)
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Replaces the user snapshot of a joined room (used after a `JoinRoom` response).
    pub async fn replace_soulseek_room_users(
        &self,
        room: &str,
        owner: Option<&str>,
        operators: &[String],
        users: &[SoulseekRoomUser],
    ) -> CoreResult<()> {
        let display = room.trim();
        let key = soulseek_username_key(display);
        let now = fmt_dt(Utc::now());
        let operators_json = serde_json::to_string(operators).unwrap_or_else(|_| "[]".to_string());
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        sqlx::query(
            "INSERT INTO soulseek_rooms (name_key, display_name, owner, operators_json, joined_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(name_key) DO UPDATE SET display_name = excluded.display_name, \
                owner = excluded.owner, operators_json = excluded.operators_json",
        )
        .bind(&key)
        .bind(display)
        .bind(owner)
        .bind(&operators_json)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query("DELETE FROM soulseek_room_users WHERE room_key = ?1")
            .bind(&key)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        for user in users {
            insert_room_user(&mut tx, &key, user).await?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn upsert_soulseek_room_user(
        &self,
        room: &str,
        user: &SoulseekRoomUser,
    ) -> CoreResult<()> {
        let key = soulseek_username_key(room);
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        insert_room_user(&mut tx, &key, user).await?;
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn remove_soulseek_room_user(&self, room: &str, username: &str) -> CoreResult<()> {
        let room_key = soulseek_username_key(room);
        let user_key = soulseek_username_key(username);
        sqlx::query("DELETE FROM soulseek_room_users WHERE room_key = ?1 AND username_key = ?2")
            .bind(&room_key)
            .bind(&user_key)
            .execute(self.pool())
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Updates presence/stats of `username` in every room where it is a member.
    pub async fn update_soulseek_room_user_presence(
        &self,
        username: &str,
        status: Option<u32>,
        upload_speed: Option<u32>,
        shared_files: Option<u32>,
        shared_folders: Option<u32>,
    ) -> CoreResult<()> {
        let user_key = soulseek_username_key(username);
        let status_i = status.map(i64::from);
        let speed_i = upload_speed.map(i64::from);
        let files_i = shared_files.map(i64::from);
        let folders_i = shared_folders.map(i64::from);
        sqlx::query(
            "UPDATE soulseek_room_users SET \
                status = COALESCE(?2, status), \
                upload_speed = COALESCE(?3, upload_speed), \
                shared_files = COALESCE(?4, shared_files), \
                shared_folders = COALESCE(?5, shared_folders) \
             WHERE username_key = ?1",
        )
        .bind(&user_key)
        .bind(status_i)
        .bind(speed_i)
        .bind(files_i)
        .bind(folders_i)
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_soulseek_rooms(&self) -> CoreResult<Vec<SoulseekRoom>> {
        let room_rows =
            sqlx::query("SELECT * FROM soulseek_rooms ORDER BY display_name COLLATE NOCASE")
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        let mut rooms = Vec::with_capacity(room_rows.len());
        for row in &room_rows {
            let key: String = row.try_get("name_key").map_err(db_err)?;
            let operators_json: String = row.try_get("operators_json").map_err(db_err)?;
            let operators: Vec<String> = serde_json::from_str(&operators_json).unwrap_or_default();
            let user_rows = sqlx::query(
                "SELECT * FROM soulseek_room_users WHERE room_key = ?1 \
                 ORDER BY status DESC, display_name COLLATE NOCASE ASC",
            )
            .bind(&key)
            .fetch_all(self.pool())
            .await
            .map_err(db_err)?;
            let mut users = Vec::with_capacity(user_rows.len());
            for user_row in &user_rows {
                users.push(row_to_soulseek_room_user(user_row)?);
            }
            rooms.push(SoulseekRoom {
                name: row.try_get("display_name").map_err(db_err)?,
                owner: row.try_get("owner").map_err(db_err)?,
                operators,
                users,
            });
        }
        Ok(rooms)
    }

    pub async fn list_soulseek_joined_room_names(&self) -> CoreResult<Vec<String>> {
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT display_name FROM soulseek_rooms ORDER BY joined_at ASC")
                .fetch_all(self.pool())
                .await
                .map_err(db_err)?;
        Ok(rows)
    }

    pub async fn insert_soulseek_room_message(
        &self,
        room: &str,
        username: &str,
        message: &str,
        from_self: bool,
    ) -> CoreResult<SoulseekRoomMessage> {
        let room_display = room.trim();
        let user_display = username.trim();
        if room_display.is_empty() || message.is_empty() {
            return Err(CoreError::InvalidInput(
                "room message requires a room and text".to_string(),
            ));
        }
        let room_key = soulseek_username_key(room_display);
        let sent_at = Utc::now();
        let result = sqlx::query(
            "INSERT INTO soulseek_room_messages \
                (room_key, display_name, username, message, from_self, sent_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(&room_key)
        .bind(room_display)
        .bind(user_display)
        .bind(message)
        .bind(i64::from(from_self))
        .bind(fmt_dt(sent_at))
        .execute(self.pool())
        .await
        .map_err(db_err)?;
        Ok(SoulseekRoomMessage {
            id: result.last_insert_rowid(),
            room: room_display.to_string(),
            username: user_display.to_string(),
            message: message.to_string(),
            from_self,
            timestamp: sent_at,
        })
    }

    /// Returns the most recent `limit` messages in `room`, oldest first.
    pub async fn list_soulseek_room_messages(
        &self,
        room: &str,
        limit: u32,
    ) -> CoreResult<Vec<SoulseekRoomMessage>> {
        let room_key = soulseek_username_key(room);
        let limit = i64::from(limit.clamp(1, 500));
        let rows = sqlx::query(
            "SELECT * FROM soulseek_room_messages WHERE room_key = ?1 \
             ORDER BY id DESC LIMIT ?2",
        )
        .bind(&room_key)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut messages = Vec::with_capacity(rows.len());
        for row in &rows {
            let sent_str: String = row.try_get("sent_at").map_err(db_err)?;
            let from_self: i64 = row.try_get("from_self").map_err(db_err)?;
            messages.push(SoulseekRoomMessage {
                id: row.try_get("id").map_err(db_err)?,
                room: row.try_get("display_name").map_err(db_err)?,
                username: row.try_get("username").map_err(db_err)?,
                message: row.try_get("message").map_err(db_err)?,
                from_self: from_self != 0,
                timestamp: parse_dt(&sent_str)?,
            });
        }
        messages.reverse();
        Ok(messages)
    }

    /// Replaces the cached public room directory received from the server.
    pub async fn replace_soulseek_room_directory(
        &self,
        rooms: &[SoulseekRoomSummary],
    ) -> CoreResult<()> {
        let now = fmt_dt(Utc::now());
        let mut tx = self.pool().begin().await.map_err(db_err)?;
        sqlx::query("DELETE FROM soulseek_room_directory")
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        for room in rooms {
            let key = soulseek_username_key(&room.name);
            sqlx::query(
                "INSERT OR REPLACE INTO soulseek_room_directory \
                    (name_key, display_name, users, updated_at) VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(&key)
            .bind(room.name.trim())
            .bind(i64::from(room.users))
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        }
        tx.commit().await.map_err(db_err)?;
        Ok(())
    }

    pub async fn list_soulseek_room_directory(&self) -> CoreResult<Vec<SoulseekRoomSummary>> {
        let rows = sqlx::query(
            "SELECT * FROM soulseek_room_directory ORDER BY users DESC, display_name COLLATE NOCASE ASC",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut rooms = Vec::with_capacity(rows.len());
        for row in &rows {
            let users: i64 = row.try_get("users").map_err(db_err)?;
            rooms.push(SoulseekRoomSummary {
                name: row.try_get("display_name").map_err(db_err)?,
                users: u32::try_from(users).unwrap_or(0),
            });
        }
        Ok(rooms)
    }
}

async fn insert_room_user(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    room_key: &str,
    user: &SoulseekRoomUser,
) -> CoreResult<()> {
    let user_key = soulseek_username_key(&user.username);
    sqlx::query(
        "INSERT INTO soulseek_room_users \
            (room_key, username_key, display_name, status, upload_speed, shared_files, \
             shared_folders, slots_full, country_code) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
         ON CONFLICT(room_key, username_key) DO UPDATE SET \
            display_name = excluded.display_name, status = excluded.status, \
            upload_speed = excluded.upload_speed, shared_files = excluded.shared_files, \
            shared_folders = excluded.shared_folders, slots_full = excluded.slots_full, \
            country_code = excluded.country_code",
    )
    .bind(room_key)
    .bind(&user_key)
    .bind(user.username.trim())
    .bind(i64::from(user.status))
    .bind(i64::from(user.upload_speed))
    .bind(i64::from(user.shared_files))
    .bind(i64::from(user.shared_folders))
    .bind(i64::from(user.slots_full))
    .bind(&user.country_code)
    .execute(&mut **tx)
    .await
    .map_err(db_err)?;
    Ok(())
}

/// Audio metadata of a library track used to enrich shared file attributes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SharedFileAudioMeta {
    pub bitrate_kbps: Option<u32>,
    pub duration_secs: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u32>,
}

/// Soulseek share metadata enrichment and social-history retention.
impl SqliteDb {
    /// Returns audio attributes for every visible library track keyed by its local path.
    pub async fn list_shared_audio_attributes(
        &self,
    ) -> CoreResult<HashMap<String, SharedFileAudioMeta>> {
        let rows = sqlx::query(
            "SELECT file_path, bitrate_kbps, duration_ms, sample_rate_hz, bit_depth \
             FROM tracks WHERE missing_at IS NULL",
        )
        .fetch_all(self.pool())
        .await
        .map_err(db_err)?;
        let mut attrs = HashMap::with_capacity(rows.len());
        for row in &rows {
            let path: String = row.try_get("file_path").map_err(db_err)?;
            let bitrate: Option<i64> = row.try_get("bitrate_kbps").map_err(db_err)?;
            let duration_ms: i64 = row.try_get("duration_ms").map_err(db_err)?;
            let sample_rate: i64 = row.try_get("sample_rate_hz").map_err(db_err)?;
            let bit_depth: Option<i64> = row.try_get("bit_depth").map_err(db_err)?;
            let to_u32 = |value: i64| u32::try_from(value).ok().filter(|v| *v > 0);
            attrs.insert(
                path,
                SharedFileAudioMeta {
                    bitrate_kbps: bitrate.and_then(to_u32),
                    duration_secs: (duration_ms > 0)
                        .then(|| u32::try_from(duration_ms / 1000).unwrap_or(u32::MAX))
                        .filter(|v| *v > 0),
                    sample_rate_hz: to_u32(sample_rate),
                    bit_depth: bit_depth.and_then(to_u32),
                },
            );
        }
        Ok(attrs)
    }

    /// Deletes Soulseek social history older than `retention_days` (0 disables pruning).
    /// Active uploads (`queued`/`requesting`/`uploading`) are never pruned.
    pub async fn prune_soulseek_history(&self, retention_days: u32) -> CoreResult<u64> {
        if retention_days == 0 {
            return Ok(0);
        }
        let days = i64::from(retention_days);
        let cutoff = fmt_dt(Utc::now() - chrono::Duration::days(days));
        let mut removed = 0u64;
        for sql in [
            "DELETE FROM soulseek_chat_messages WHERE sent_at < ?1",
            "DELETE FROM soulseek_room_messages WHERE sent_at < ?1",
            "DELETE FROM soulseek_room_directory WHERE updated_at < ?1",
            "DELETE FROM soulseek_uploads WHERE updated_at < ?1 \
             AND status NOT IN ('queued', 'requesting', 'uploading')",
        ] {
            let result = sqlx::query(sql)
                .bind(&cutoff)
                .execute(self.pool())
                .await
                .map_err(db_err)?;
            removed = removed.saturating_add(result.rows_affected());
        }
        Ok(removed)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod soulseek_retention_tests {
    use super::*;

    #[tokio::test]
    async fn prune_soulseek_history_removes_old_terminal_rows_only() {
        let db = SqliteDb::connect_in_memory().await.unwrap();
        let old = "2000-01-01T00:00:00.000Z";
        let now = fmt_dt(Utc::now());
        sqlx::query(
            "INSERT INTO soulseek_chat_messages \
             (username_key, display_name, direction, message, sent_at) \
             VALUES ('bob', 'bob', 'in', 'old chat', ?1)",
        )
        .bind(old)
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO soulseek_chat_messages \
             (username_key, display_name, direction, message, sent_at) \
             VALUES ('bob', 'bob', 'in', 'fresh chat', ?1)",
        )
        .bind(&now)
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO soulseek_room_messages \
             (room_key, display_name, username, message, from_self, sent_at) \
             VALUES ('room', 'Room', 'bob', 'old room', 0, ?1)",
        )
        .bind(old)
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO soulseek_uploads \
             (username_key, display_name, virtual_path, total_bytes, uploaded_bytes, status, started_at, updated_at) \
             VALUES ('bob', 'bob', '@@x', 1, 1, 'completed', ?1, ?1)",
        )
        .bind(old)
        .execute(db.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO soulseek_uploads \
             (username_key, display_name, virtual_path, total_bytes, uploaded_bytes, status, started_at, updated_at) \
             VALUES ('bob', 'bob', '@@y', 1, 0, 'uploading', ?1, ?1)",
        )
        .bind(old)
        .execute(db.pool())
        .await
        .unwrap();

        assert_eq!(db.prune_soulseek_history(0).await.unwrap(), 0);
        let removed = db.prune_soulseek_history(30).await.unwrap();
        assert_eq!(removed, 3);
        let chats = db.list_soulseek_chat_messages("bob", 10).await.unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0].message, "fresh chat");
        let uploads = db.list_soulseek_uploads(10).await.unwrap();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].status, UploadStatus::Uploading);
    }
}
