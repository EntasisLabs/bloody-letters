#include "hemoglyph_abi.h"

/* Compile-time C11 ABI layout assertions matching Rust #[repr(C)] and Blood @repr(C). */
_Static_assert(HEMO_ABI_VERSION == 1u, "HEMO_ABI_VERSION must be 1");
_Static_assert(sizeof(HemoHandleStats) == 24u, "HemoHandleStats layout mismatch");
_Static_assert(sizeof(HemoSnapshotMeta) == 32u, "HemoSnapshotMeta layout mismatch");
_Static_assert(sizeof(HemoNodeInfo) == 24u, "HemoNodeInfo layout mismatch");
_Static_assert(sizeof(HemoPropInfo) == 32u, "HemoPropInfo layout mismatch");
_Static_assert(sizeof(HemoStyleInfo) == 112u, "HemoStyleInfo layout mismatch");
_Static_assert(sizeof(HemoCommitInfo) == 24u, "HemoCommitInfo layout mismatch");
_Static_assert(sizeof(HemoEventInfo) == 32u, "HemoEventInfo layout mismatch");

uint32_t hemo_c_header_abi_version(void) {
    return HEMO_ABI_VERSION;
}
