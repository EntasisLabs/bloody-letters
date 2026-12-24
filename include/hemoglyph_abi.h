#ifndef HEMOGLYPH_ABI_H
#define HEMOGLYPH_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Versioned C ABI contract between Grapheme (Rust) and Hemoglyph (Blood). */
#define HEMO_ABI_VERSION 1u

/* Status codes returned by C ABI functions. */
typedef enum HemoStatus {
    HEMO_OK = 0,
    HEMO_ERR_ABI_MISMATCH = 1,
    HEMO_ERR_INVALID_ARG = 2,
    HEMO_ERR_BUFFER_TOO_SMALL = 3,
    HEMO_ERR_COMPILE = 4,
    HEMO_ERR_STALE_ACTION = 5,
    HEMO_ERR_PAYLOAD_INVALID = 6,
    HEMO_ERR_CAPABILITY_REFUSED = 7,
    HEMO_ERR_RUNTIME = 8,
    HEMO_ERR_FUEL_EXHAUSTED = 9,
    HEMO_ERR_RELOAD_FAILED = 10,
    HEMO_ERR_QUEUE_CLOSED = 11,
    HEMO_ERR_EMPTY = 12,
    HEMO_ERR_IO = 13,
    HEMO_ERR_PANIC = 99
} HemoStatus;

/* Discriminator for EvalNode property values. */
typedef enum HemoPropKind {
    HEMO_PROP_UNIT = 0,
    HEMO_PROP_BOOL = 1,
    HEMO_PROP_INT = 2,
    HEMO_PROP_FLOAT = 3,
    HEMO_PROP_STRING = 4,
    HEMO_PROP_FLOAT_LIST = 5,
    HEMO_PROP_STYLE = 6,
    HEMO_PROP_OTHER = 7
} HemoPropKind;

/* Discriminator for worker events polled off the UI thread. */
typedef enum HemoEventKind {
    HEMO_EVENT_NONE = 0,
    HEMO_EVENT_STEP = 1,
    HEMO_EVENT_COMMIT = 2,
    HEMO_EVENT_RELOAD_OK = 3,
    HEMO_EVENT_ERROR = 4
} HemoEventKind;

/* Style size discriminator for width/height. */
typedef enum HemoSizeKind {
    HEMO_SIZE_UNSET = 0,
    HEMO_SIZE_FILL = 1,
    HEMO_SIZE_HUG = 2,
    HEMO_SIZE_PX = 3
} HemoSizeKind;

/* Bitflags for HemoStyleInfo.has_flags. */
#define HEMO_STYLE_HAS_WIDTH        (1u << 0)
#define HEMO_STYLE_HAS_HEIGHT       (1u << 1)
#define HEMO_STYLE_HAS_MIN_W        (1u << 2)
#define HEMO_STYLE_HAS_MAX_W        (1u << 3)
#define HEMO_STYLE_HAS_MIN_H        (1u << 4)
#define HEMO_STYLE_HAS_MAX_H        (1u << 5)
#define HEMO_STYLE_HAS_PADDING      (1u << 6)
#define HEMO_STYLE_HAS_GAP          (1u << 7)
#define HEMO_STYLE_HAS_ALIGN        (1u << 8)
#define HEMO_STYLE_HAS_JUSTIFY      (1u << 9)
#define HEMO_STYLE_HAS_FILL         (1u << 10)
#define HEMO_STYLE_HAS_COLOR        (1u << 11)
#define HEMO_STYLE_HAS_FONT_SIZE    (1u << 12)
#define HEMO_STYLE_HAS_FONT_WEIGHT  (1u << 13)
#define HEMO_STYLE_HAS_RADIUS       (1u << 14)
#define HEMO_STYLE_HAS_BORDER       (1u << 15)
#define HEMO_STYLE_HAS_OPACITY      (1u << 16)
#define HEMO_STYLE_HAS_VISIBLE      (1u << 17)
#define HEMO_STYLE_HAS_HOVER_FILL   (1u << 18)
#define HEMO_STYLE_HAS_HOVER_COLOR  (1u << 19)
#define HEMO_STYLE_HAS_PRESSED_FILL (1u << 20)
#define HEMO_STYLE_IS_MONO          (1u << 21)
#define HEMO_STYLE_MARGIN_X_AUTO    (1u << 22)
#define HEMO_STYLE_TRANSFORM_UPPER  (1u << 23)
#define HEMO_STYLE_HAS_HOVER_BORDER (1u << 24)
#define HEMO_STYLE_DIR_COLUMN       (1u << 25)
#define HEMO_STYLE_HAS_MARGIN       (1u << 26)
#define HEMO_STYLE_WRAP             (1u << 27)

/* Alignment codes (0 = start, 1 = center, 2 = end, 3 = stretch). */
#define HEMO_ALIGN_START   0u
#define HEMO_ALIGN_CENTER  1u
#define HEMO_ALIGN_END     2u
#define HEMO_ALIGN_STRETCH 3u

/* Justify codes (0 = start, 1 = center, 2 = end, 3 = space-between). */
#define HEMO_JUSTIFY_START   0u
#define HEMO_JUSTIFY_CENTER  1u
#define HEMO_JUSTIFY_END     2u
#define HEMO_JUSTIFY_BETWEEN 3u

/* Opaque heap handles with explicit destroy ownership. */
typedef struct HemoSession HemoSession;
typedef struct HemoSnapshot HemoSnapshot;
typedef struct HemoCommit HemoCommit;

typedef struct HemoHandleStats {
    uint64_t live_sessions;
    uint64_t live_snapshots;
    uint64_t live_commits;
} HemoHandleStats;

typedef struct HemoSnapshotMeta {
    uint64_t revision;
    uint32_t node_count;
    uint32_t root_index;
    uint32_t action_count;
    uint32_t theme_token_count;
    uint32_t has_theme;
    uint32_t _reserved;
} HemoSnapshotMeta;

typedef struct HemoNodeInfo {
    uint32_t index;
    uint32_t child_count;
    uint32_t prop_count;
    uint32_t event_count;
    uint32_t has_style;
    uint32_t _reserved;
} HemoNodeInfo;

typedef struct HemoPropInfo {
    uint32_t kind;
    uint32_t bool_val;
    int64_t int_val;
    double float_val;
    uint32_t list_len;
    uint32_t _reserved;
} HemoPropInfo;

typedef struct HemoStyleInfo {
    uint32_t has_flags;
    uint32_t width_kind;
    float width_px;
    uint32_t height_kind;
    float height_px;
    float min_w;
    float max_w;
    float min_h;
    float max_h;
    float pad_top;
    float pad_right;
    float pad_bottom;
    float pad_left;
    float gap;
    float radius;
    float border_width;
    float opacity;
    float font_size;
    uint32_t font_weight;
    uint32_t align;
    uint32_t justify;
    uint32_t visible;
    /* Packed 0xRRGGBBAA colors. */
    uint32_t fill_rgba;
    uint32_t color_rgba;
    uint32_t border_rgba;
    uint32_t hover_fill_rgba;
    uint32_t hover_color_rgba;
    uint32_t pressed_fill_rgba;
    uint32_t hover_border_rgba;
    float margin_top;
    float margin_right;
    float margin_bottom;
    float margin_left;
    uint32_t _reserved;
} HemoStyleInfo;

typedef struct HemoCommitInfo {
    uint64_t revision;
    uint32_t changed_field_count;
    uint32_t effect_count;
    uint32_t cancelled;
    uint32_t _reserved;
} HemoCommitInfo;

typedef struct HemoEventInfo {
    uint32_t kind;
    int32_t status_code;
    uint64_t request_id;
    uint64_t revision;
    uint32_t has_snapshot;
    uint32_t _reserved;
} HemoEventInfo;

/* ABI version and diagnostics */
uint32_t hemo_abi_version(void);
void hemo_debug_handle_stats(HemoHandleStats *out_stats);
int32_t hemo_last_error_code(void);
int32_t hemo_last_error_json(uint8_t *out_buf, size_t out_cap, size_t *out_len);
void hemo_clear_last_error(void);

/* Session lifecycle (dedicated off-UI-thread worker) */
HemoSession *hemo_session_create(
    uint32_t abi_version,
    const uint8_t *source_ptr,
    size_t source_len,
    const uint8_t *config_json_ptr,
    size_t config_json_len
);
void hemo_session_destroy(HemoSession *session);
int32_t hemo_session_wake_fd(const HemoSession *session);
void hemo_session_drain_wake(const HemoSession *session);

/* Snapshots, sync/async action dispatch, hot reload, store inspection */
HemoSnapshot *hemo_session_current_snapshot(HemoSession *session);

HemoCommit *hemo_session_invoke_action_sync(
    HemoSession *session,
    const uint8_t *action_id_ptr,
    size_t action_id_len,
    const uint8_t *payload_json_ptr,
    size_t payload_json_len
);

int32_t hemo_session_dispatch_action_async(
    HemoSession *session,
    const uint8_t *action_id_ptr,
    size_t action_id_len,
    const uint8_t *payload_json_ptr,
    size_t payload_json_len,
    uint64_t *out_request_id
);

int32_t hemo_session_poll_event(
    HemoSession *session,
    HemoEventInfo *out_info,
    HemoSnapshot **out_snapshot
);

int32_t hemo_session_reload_sync(
    HemoSession *session,
    const uint8_t *source_ptr,
    size_t source_len
);

int32_t hemo_session_dispatch_reload_async(
    HemoSession *session,
    const uint8_t *source_ptr,
    size_t source_len,
    uint64_t *out_request_id
);

int32_t hemo_session_store_json(
    HemoSession *session,
    const uint8_t *store_ptr,
    size_t store_len,
    uint8_t *out_buf,
    size_t out_cap,
    size_t *out_len
);

int32_t hemo_compile_artifact_json(
    uint32_t abi_version,
    const uint8_t *source_ptr,
    size_t source_len,
    const uint8_t *config_json_ptr,
    size_t config_json_len,
    uint8_t *out_buf,
    size_t out_cap,
    size_t *out_len
);

/* Commit inspection */
int32_t hemo_commit_info(const HemoCommit *commit, HemoCommitInfo *out_info);
HemoSnapshot *hemo_commit_snapshot(const HemoCommit *commit);
int32_t hemo_commit_diff_json(const HemoCommit *commit, uint8_t *out_buf, size_t out_cap, size_t *out_len);
void hemo_commit_destroy(HemoCommit *commit);

/* Typed zero-JSON EvalTree snapshot inspection */
int32_t hemo_snapshot_meta(const HemoSnapshot *snap, HemoSnapshotMeta *out_meta);
int32_t hemo_snapshot_glyph_name(const HemoSnapshot *snap, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_store_name(const HemoSnapshot *snap, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_theme_name(const HemoSnapshot *snap, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_ir_json(const HemoSnapshot *snap, uint8_t *out_buf, size_t out_cap, size_t *out_len);

int32_t hemo_snapshot_node_info(const HemoSnapshot *snap, uint32_t node_idx, HemoNodeInfo *out_info);
int32_t hemo_snapshot_node_key(const HemoSnapshot *snap, uint32_t node_idx, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_node_prim(const HemoSnapshot *snap, uint32_t node_idx, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_node_role(const HemoSnapshot *snap, uint32_t node_idx, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_node_child(const HemoSnapshot *snap, uint32_t node_idx, uint32_t child_pos, uint32_t *out_child_idx);

int32_t hemo_snapshot_node_prop_info(const HemoSnapshot *snap, uint32_t node_idx, uint32_t prop_pos, HemoPropInfo *out_info);
int32_t hemo_snapshot_node_prop_name(const HemoSnapshot *snap, uint32_t node_idx, uint32_t prop_pos, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_node_prop_str(const HemoSnapshot *snap, uint32_t node_idx, uint32_t prop_pos, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_node_prop_float_at(const HemoSnapshot *snap, uint32_t node_idx, uint32_t prop_pos, uint32_t elem_idx, double *out_val);

int32_t hemo_snapshot_node_event_name(const HemoSnapshot *snap, uint32_t node_idx, uint32_t ev_pos, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_node_event_action_id(const HemoSnapshot *snap, uint32_t node_idx, uint32_t ev_pos, uint8_t *out_buf, size_t out_cap, size_t *out_len);

int32_t hemo_snapshot_theme_color(
    const HemoSnapshot *snap,
    uint32_t dark_mode,
    const uint8_t *token_ptr,
    size_t token_len,
    uint32_t *out_rgba
);
int32_t hemo_snapshot_node_style(const HemoSnapshot *snap, uint32_t node_idx, uint32_t dark_mode, HemoStyleInfo *out_style);
int32_t hemo_snapshot_node_style_for_viewport(
    const HemoSnapshot *snap,
    uint32_t node_idx,
    uint32_t dark_mode,
    float vp_w,
    float vp_h,
    HemoStyleInfo *out_style
);

int32_t hemo_snapshot_action_id(const HemoSnapshot *snap, uint32_t action_idx, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_action_key(const HemoSnapshot *snap, uint32_t action_idx, uint8_t *out_buf, size_t out_cap, size_t *out_len);
int32_t hemo_snapshot_action_event(const HemoSnapshot *snap, uint32_t action_idx, uint8_t *out_buf, size_t out_cap, size_t *out_len);

void hemo_snapshot_destroy(HemoSnapshot *snap);

#ifdef __cplusplus
}
#endif

#endif /* HEMOGLYPH_ABI_H */
