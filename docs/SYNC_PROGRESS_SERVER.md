# Cross-Device Watch Progress Sync (`POST /progress`)

WinStream's client now syncs **Continue Watching**, exact playback timestamps (`position_secs`, `duration_secs`), `season_number` / `episode_number`, completion state, and deletions via `POST https://winstreamauth.pitchin.in/progress`.

Until this table and route are added on Hostinger, WinStream safely skips `POST /progress` on `HTTP 404` without affecting playlist sync.

---

## 1. MySQL Table (phpMyAdmin → `u139947656_winstream` → SQL)

```sql
CREATE TABLE IF NOT EXISTS `watch_progress` (
  `profile_id`     VARCHAR(64)  NOT NULL,
  `plugin_id`      VARCHAR(128) NOT NULL,
  `item_id`        VARCHAR(128) NOT NULL,
  `episode_key`    VARCHAR(128) NOT NULL DEFAULT '',
  `id`             VARCHAR(64)  NOT NULL,
  `title`          VARCHAR(255) NOT NULL,
  `episode_title`  VARCHAR(255) DEFAULT NULL,
  `season_number`  INT UNSIGNED DEFAULT NULL,
  `episode_number` INT UNSIGNED DEFAULT NULL,
  `stream_type`    VARCHAR(32)  NOT NULL DEFAULT 'mp4',
  `quality`        VARCHAR(32)  NOT NULL DEFAULT 'HLS',
  `category`       VARCHAR(32)  NOT NULL DEFAULT 'movies',
  `poster_url`     TEXT         DEFAULT NULL,
  `position_secs`  DOUBLE       NOT NULL DEFAULT 0,
  `duration_secs`  DOUBLE       NOT NULL DEFAULT 0,
  `completed`      TINYINT(1)   NOT NULL DEFAULT 0,
  `updated_at`     BIGINT       NOT NULL,
  `synced_at`      BIGINT       NOT NULL,
  `deleted_at`     BIGINT       DEFAULT NULL,
  PRIMARY KEY (`profile_id`, `plugin_id`, `item_id`, `episode_key`),
  KEY `idx_watch_progress_profile_synced` (`profile_id`, `synced_at`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
```

---

## 2. PHP Route Handler (`POST /progress`)

Add this route alongside your existing `POST /sync` handler using your existing `$pdo` and authenticated `$userId` (from the `Authorization: Bearer <token>` middleware):

```php
if ($method === 'POST' && $path === '/progress') {
    $body = json_decode(file_get_contents('php://input'), true);
    if (!is_array($body)) {
        http_response_code(400);
        echo json_encode(['error' => 'Invalid JSON body']);
        exit;
    }

    $profileId = trim((string)($body['profile_id'] ?? ''));
    $lastSyncedAt = (int)($body['last_synced_at'] ?? 0);
    $changes = is_array($body['changes'] ?? null) ? $body['changes'] : [];

    if ($profileId === '') {
        http_response_code(400);
        echo json_encode(['error' => 'profile_id is required']);
        exit;
    }

    // Verify profile belongs to the authenticated user
    $check = $pdo->prepare('SELECT id FROM profiles WHERE id = ? AND user_id = ? LIMIT 1');
    $check->execute([$profileId, $userId]);
    if (!$check->fetchColumn()) {
        http_response_code(404);
        echo json_encode(['error' => 'Profile not found']);
        exit;
    }

    $serverTime = (int)round(microtime(true) * 1000);

    $upsert = $pdo->prepare(
        'INSERT INTO watch_progress (
            id, profile_id, plugin_id, item_id, episode_key,
            title, episode_title, season_number, episode_number,
            stream_type, quality, category, poster_url,
            position_secs, duration_secs, completed, updated_at, synced_at, deleted_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON DUPLICATE KEY UPDATE
            id             = IF(VALUES(updated_at) >= updated_at, VALUES(id), id),
            title          = IF(VALUES(updated_at) >= updated_at, VALUES(title), title),
            episode_title  = IF(VALUES(updated_at) >= updated_at, VALUES(episode_title), episode_title),
            season_number  = IF(VALUES(updated_at) >= updated_at, VALUES(season_number), season_number),
            episode_number = IF(VALUES(updated_at) >= updated_at, VALUES(episode_number), episode_number),
            stream_type    = IF(VALUES(updated_at) >= updated_at, VALUES(stream_type), stream_type),
            quality        = IF(VALUES(updated_at) >= updated_at, VALUES(quality), quality),
            category       = IF(VALUES(updated_at) >= updated_at, VALUES(category), category),
            poster_url     = IF(VALUES(updated_at) >= updated_at, VALUES(poster_url), poster_url),
            position_secs  = IF(VALUES(updated_at) >= updated_at, VALUES(position_secs), position_secs),
            duration_secs  = IF(VALUES(updated_at) >= updated_at, VALUES(duration_secs), duration_secs),
            completed      = IF(VALUES(updated_at) >= updated_at, VALUES(completed), completed),
            deleted_at     = IF(VALUES(updated_at) >= updated_at, VALUES(deleted_at), deleted_at),
            synced_at      = IF(VALUES(updated_at) >= updated_at, VALUES(synced_at), synced_at),
            updated_at     = IF(VALUES(updated_at) >= updated_at, VALUES(updated_at), updated_at)'
    );

    foreach ($changes as $item) {
        if (!is_array($item)) {
            continue;
        }
        $pluginId = substr(trim((string)($item['plugin_id'] ?? '')), 0, 128);
        $itemId   = substr(trim((string)($item['item_id'] ?? '')), 0, 128);
        $epKey    = substr((string)($item['episode_key'] ?? ''), 0, 128);
        if ($pluginId === '' || $itemId === '') {
            continue;
        }

        $updatedAt = (int)($item['updated_at'] ?? $serverTime);
        // Clamp far-future client clocks so one skewed device cannot permanently win LWW
        if ($updatedAt > $serverTime + 60000) {
            $updatedAt = $serverTime;
        }

        $upsert->execute([
            substr((string)($item['id'] ?? ''), 0, 64),
            $profileId,
            $pluginId,
            $itemId,
            $epKey,
            substr((string)($item['title'] ?? ''), 0, 255),
            isset($item['episode_title']) && $item['episode_title'] !== null
                ? substr((string)$item['episode_title'], 0, 255) : null,
            isset($item['season_number']) && $item['season_number'] !== null
                ? (int)$item['season_number'] : null,
            isset($item['episode_number']) && $item['episode_number'] !== null
                ? (int)$item['episode_number'] : null,
            substr((string)($item['stream_type'] ?? 'mp4'), 0, 32),
            substr((string)($item['quality'] ?? 'HLS'), 0, 32),
            substr((string)($item['category'] ?? 'movies'), 0, 32),
            isset($item['poster_url']) && $item['poster_url'] !== null
                ? (string)$item['poster_url'] : null,
            max(0.0, (float)($item['position_secs'] ?? 0)),
            max(0.0, (float)($item['duration_secs'] ?? 0)),
            !empty($item['completed']) ? 1 : 0,
            $updatedAt,
            $serverTime,
            isset($item['deleted_at']) && $item['deleted_at'] !== null
                ? (int)$item['deleted_at'] : null,
        ]);
    }

    $select = $pdo->prepare(
        'SELECT id, profile_id, plugin_id, item_id, episode_key,
                title, episode_title, season_number, episode_number,
                stream_type, quality, category, poster_url,
                position_secs, duration_secs, completed, updated_at, deleted_at
         FROM watch_progress
         WHERE profile_id = ? AND synced_at > ?
         ORDER BY synced_at ASC'
    );
    $select->execute([$profileId, $lastSyncedAt]);

    $out = [];
    while ($row = $select->fetch(PDO::FETCH_ASSOC)) {
        $out[] = [
            'id'             => (string)$row['id'],
            'profile_id'     => (string)$row['profile_id'],
            'plugin_id'      => (string)$row['plugin_id'],
            'item_id'        => (string)$row['item_id'],
            'episode_key'    => (string)$row['episode_key'],
            'title'          => (string)$row['title'],
            'episode_title'  => $row['episode_title'] !== null ? (string)$row['episode_title'] : null,
            'season_number'  => $row['season_number'] !== null ? (int)$row['season_number'] : null,
            'episode_number' => $row['episode_number'] !== null ? (int)$row['episode_number'] : null,
            'stream_type'    => (string)$row['stream_type'],
            'quality'        => (string)$row['quality'],
            'category'       => (string)$row['category'],
            'poster_url'     => $row['poster_url'] !== null ? (string)$row['poster_url'] : null,
            'position_secs'  => (float)$row['position_secs'],
            'duration_secs'  => (float)$row['duration_secs'],
            'completed'      => ((int)$row['completed']) !== 0,
            'updated_at'     => (int)$row['updated_at'],
            'deleted_at'     => $row['deleted_at'] !== null ? (int)$row['deleted_at'] : null,
        ];
    }

    http_response_code(200);
    echo json_encode([
        'server_time' => $serverTime,
        'changes'     => $out,
    ]);
    exit;
}
```

> **Note:** Check the exact column name in `profiles` for user ownership (`user_id` above) and match your existing `POST /sync` auth check if it uses a different column name. Notice signed CDN `stream_url` values are intentionally excluded—WinStream re-resolves fresh stream URLs automatically on the receiving device when you open a synced **Continue Watching** item.

---

## 3. Optional Server Upgrades: Profile Delete & `playlist_items.synced_at`

To support **profile soft-deletion** and prevent offline-then-online clock-skew skips on **`POST /sync` (playlists)**:

```sql
ALTER TABLE `playlist_items`
  ADD COLUMN `synced_at` BIGINT NOT NULL DEFAULT 0,
  ADD INDEX `idx_playlist_items_profile_synced` (`profile_id`, `synced_at`);
UPDATE `playlist_items` SET `synced_at` = `updated_at` WHERE `synced_at` = 0;
```

In `index.php`:
- In **`POST /profiles`**: accept nullable `deleted_at` instead of hardcoding `NULL`:
  ```php
  $deletedAt = isset($body['deleted_at']) && $body['deleted_at'] !== null
      ? (int) $body['deleted_at']
      : null;
  // Pass $deletedAt as the 6th execute() parameter instead of literal NULL
  ```
- In **`POST /sync`**: write `$serverTime = nowMs();` into `synced_at` on `INSERT` / `ON DUPLICATE KEY UPDATE` (`VALUES(updated_at) >= updated_at`, keeping `updated_at` last!) and change the pull query to `WHERE profile_id = ? AND synced_at > ? ORDER BY synced_at ASC`.

