#pragma once
#include <stdint.h>

struct archive_entry;
const char *archive_entry_pathname(struct archive_entry *);
int64_t archive_entry_size(struct archive_entry *);
