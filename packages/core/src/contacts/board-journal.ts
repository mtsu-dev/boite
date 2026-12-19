/**
 * The tables of the retired shared board. Nothing reads or writes them any
 * more; the schema still creates them so a journal keeps the rows an older
 * version stored.
 */
import type { Database } from 'bun:sqlite';

export function createSharedBoard(db: Database): void {
  db.exec(`CREATE TABLE IF NOT EXISTS shared_board_heads (
    association TEXT PRIMARY KEY, revision INTEGER NOT NULL DEFAULT 0, notified INTEGER NOT NULL DEFAULT 0
  );
  CREATE TABLE IF NOT EXISTS shared_board_entries (
    association TEXT NOT NULL, id TEXT NOT NULL, data TEXT NOT NULL CHECK(json_valid(data)), PRIMARY KEY(association,id)
  );
  CREATE TABLE IF NOT EXISTS shared_board_changes (
    association TEXT NOT NULL, revision INTEGER NOT NULL, data TEXT NOT NULL CHECK(json_valid(data)), PRIMARY KEY(association,revision)
  );
  CREATE TABLE IF NOT EXISTS shared_board_commands (
    seq INTEGER PRIMARY KEY, association TEXT NOT NULL, actor TEXT NOT NULL, request TEXT NOT NULL,
    fingerprint TEXT NOT NULL, data TEXT NOT NULL CHECK(json_valid(data)), result TEXT,
    UNIQUE(association,actor,request)
  );
  CREATE TABLE IF NOT EXISTS shared_board_progress (
    association TEXT NOT NULL, card TEXT NOT NULL, data TEXT NOT NULL CHECK(json_valid(data)),
    delivered INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(association,card)
  );`);
}
