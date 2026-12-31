#ifndef OMACUS_MOBILE_H
#define OMACUS_MOBILE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct OmacusBook OmacusBook;

typedef struct {
    const uint8_t *data;
    size_t len;
} OmacusBytes;

typedef struct {
    int32_t status;
    OmacusBytes bytes;
} OmacusReply;

enum {
    OMACUS_OK = 0,
    OMACUS_INVALID_INPUT = 1,
    OMACUS_INVALID_BOOK = 2,
    OMACUS_NO_PAGE = 3,
    OMACUS_DUPLICATE_PAGE = 4,
    OMACUS_INTERNAL = 5
};

/* Synchronous. Serialize calls per book on a background queue. Inputs are
 * borrowed for one call (NULL only for zero bytes). On success *out is owned
 * by the caller; close once. On failure *out is NULL. Never load as new. */
int32_t omacus_new(OmacusBook **out);
int32_t omacus_load(OmacusBytes saved, OmacusBook **out);
void omacus_close(OmacusBook *book);

/* IDs are caller-generated stable ASCII identifiers. Text is UTF-8.
 * Add creates a blank page. Edit replaces an existing page's entire text. */
int32_t omacus_add(OmacusBook *book, OmacusBytes id);
int32_t omacus_edit(OmacusBook *book, OmacusBytes id, OmacusBytes text);

/* Snapshot and answers return UTF-8 JSON; save returns opaque binary data.
 * Answers reads the current page, echoing the caller's revision. Copy reply
 * bytes before freeing the unmodified reply exactly once, even on error. */
OmacusReply omacus_snapshot(OmacusBook *book);
OmacusReply omacus_answers(OmacusBook *book, OmacusBytes id, uint64_t revision);
OmacusReply omacus_save(OmacusBook *book);
void omacus_free_reply(OmacusReply reply);

/* Serial, synchronous, foreground only. Request fields are borrowed during
 * send. Headers are JSON [name,value] pairs. Return the HTTP status (zero
 * for transport failure) and keep the response JSON alive until the next
 * send or the enclosing call returns. No redirects, no request logging. */
typedef struct {
    void *context;
    uint16_t (*send)(void *context, OmacusBytes method, OmacusBytes path,
                     OmacusBytes headers, OmacusBytes body, OmacusBytes *response);
} OmacusRelay;

typedef struct OmacusPairing OmacusPairing;
typedef struct OmacusSession OmacusSession;

enum {
    OMACUS_OFFLINE = 10,
    OMACUS_WAITING = 11,
    OMACUS_MISMATCH = 12,
    OMACUS_REJECTED = 13,
    OMACUS_STALE = 14,
    OMACUS_CONFLICT = 15,
    OMACUS_REVIEW = 16,
    OMACUS_HTTP = 17
};

/* Match returns JSON {numbers, words}. Confirm only after comparing both;
 * selected is a JSON string array of explicitly chosen offline page IDs.
 * Close each successful out handle once, even after confirmation. */
int32_t omacus_pair(OmacusRelay relay, OmacusBytes code, OmacusBytes name, OmacusPairing **out);
OmacusReply omacus_pair_match(OmacusPairing *pair);
int32_t omacus_pair_poll(OmacusPairing *pair, OmacusRelay relay);
int32_t omacus_pair_confirm(OmacusPairing *pair, OmacusRelay relay,
                            OmacusBytes numbers, OmacusBytes words, OmacusBytes offline,
                            OmacusBytes selected, OmacusSession **out);
void omacus_pair_close(OmacusPairing *pair);

/* Checkpoint is PRIVATE PLAINTEXT: seal before persistence. Only reopen
 * authenticated bytes. Snapshot returns JSON {pages, pending}. Free all replies with
 * omacus_free_reply. On INTERNAL discard the handle. */
int32_t omacus_sync_open(OmacusBytes checkpoint, OmacusSession **out);
OmacusReply omacus_sync_checkpoint(OmacusSession *session);
OmacusReply omacus_sync_snapshot(OmacusSession *session);
int32_t omacus_sync_edit(OmacusSession *session, OmacusBytes id, OmacusBytes text);
int32_t omacus_sync_exchange(OmacusSession *session, OmacusRelay relay);
void omacus_sync_close(OmacusSession *session);

#ifdef __cplusplus
}
#endif
#endif
