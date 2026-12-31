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

#ifdef __cplusplus
}
#endif
#endif
