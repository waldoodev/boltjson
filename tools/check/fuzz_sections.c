// Where the tables for coverage start and end. On Windows the linker sorts sections by what comes
// after the "$", and the tables themselves are in "$CM" and "$M". tools/check/fuzz.sh needs this.
#include <stdint.h>

__attribute__((section(".SCOV$CA"), used)) uint64_t __start___sancov_cntrs = 0;
__attribute__((section(".SCOV$CZ"), used, aligned(1))) uint8_t __stop___sancov_cntrs = 0;
__attribute__((section(".SCOVP$A"), used)) uint64_t __start___sancov_pcs = 0;
__attribute__((section(".SCOVP$Z"), used)) uint64_t __stop___sancov_pcs = 0;
