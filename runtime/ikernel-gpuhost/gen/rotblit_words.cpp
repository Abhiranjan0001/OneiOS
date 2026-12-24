// SPDX-License-Identifier: GPL-3.0-or-later

// Writes src/rotblit_words.rs: the PM4 words NativeMetal V2's A740 emitter gives for one quarter-turn copy of an
// iOS display framebuffer (1600x2560 linear BGRA8) into a panel buffer (2560x1600 linear RGBA8, the byte order the
// scanout link takes: the 2D engine swaps the channels as it copies) on the 2D engine
// (NM_CMD_BLIT_COPY_TEXTURE with NM_CMD_FLAG_COPY_ROTATE), and where in them the turn and the two addresses sit.
// The generator finds those places itself: it emits the copy for both turns and for address sets that differ in
// every address word, and fails unless exactly those words change. Built and run by the `rotblit_matches_emitter`
// test (tests/rotblit.rs) against external/UniXNU-NativeMetal (or NATIVE_METAL_SRC).

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <initializer_list>
#include <vector>

#include "native_metal/command_batch.h"
#include "pm4_a740/ib_writer.hpp"

namespace {

constexpr uint32_t kSrcW = 1600, kSrcH = 2560, kSrcStride = kSrcW * 4;
// The same framebuffer compressed in place (UBWC 4, as V2 lays out a 1600x2560 BGRA8 surface): flags first, the
// pixels after them at kUbwcPixels, the same pitch; kUbwcBytes in all.
constexpr uint64_t kUbwcPixels = 81920, kUbwcBytes = 16465920;
// The panel buffers' rows: the Tab S9's gralloc pads a linear 2560-pixel RGBA8 row to 2816 pixels (11264 bytes; seen in
// the panel ring's refusal on the first boot). The ring refuses buffers of any other stride.
constexpr uint32_t kDstW = 2560, kDstH = 1600, kDstStride = 2816 * 4;

NmResourceDescriptor surface(uint64_t id, uint64_t va, uint32_t w, uint32_t h, uint32_t stride, uint16_t fmt,
                             bool ubwc = false) {
    NmResourceDescriptor d{};
    d.token.id = id;
    d.token.generation = 1;
    d.token.kind = NM_RES_EXTERNAL_IOSURFACE;
    d.gpu_addr.va = va;
    d.gpu_addr.address_space_generation = 1;
    d.gpu_addr.size_bytes = ubwc ? kUbwcBytes : uint64_t(stride) * h;
    d.gpu_addr.align_bytes = 4096;
    d.visibility.coherency_mode = NM_COHERENCY_OWNED_COHERENT;
    d.visibility.cpu_access_mask = 3;
    d.visibility.gpu_access_mask = 3;
    d.layout = ubwc ? NM_LAYOUT_UBWC_4 : NM_LAYOUT_LINEAR;
    d.pixel_format = fmt;
    d.width = w;
    d.height = h;
    d.stride_bytes = stride;
    return d;
}

bool emit(uint32_t turn, uint64_t src, uint64_t dst, std::vector<uint32_t> &words, bool ubwc = false) {
    const std::vector<NmResourceDescriptor> ress = {surface(1, src, kSrcW, kSrcH, kSrcStride, NM_FMT_BGRA8_UNORM, ubwc),
                                                    surface(2, dst, kDstW, kDstH, kDstStride, NM_FMT_RGBA8_UNORM)};
    NmCommandRecord c{};
    c.opcode = NM_CMD_BLIT_COPY_TEXTURE;
    c.flags = NM_CMD_FLAG_SAFE_SPLIT_POINT | (turn << NM_CMD_FLAG_COPY_ROTATE_SHIFT);
    c.resource_start = 0;
    c.resource_count = 2;
    c.inline_args[0] = src;
    c.inline_args[1] = dst;
    c.inline_args[2] = uint64_t(kSrcW) | (uint64_t(kSrcH) << 32);
    c.inline_args[3] = uint64_t(kSrcStride) | (uint64_t(kDstStride) << 32);
    c.inline_args[4] = uint64_t(NM_FMT_BGRA8_UNORM) | (uint64_t(NM_FMT_RGBA8_UNORM) << 16) |
                       (ubwc ? uint64_t(NM_LAYOUT_UBWC_4) << 32 : 0);
    const NmRelocEntry rels[2] = {NmRelocEntry{0, 0, 0, src, 1, 0}, NmRelocEntry{0, 1, 0, dst, 2, 0}};

    NmCommandBatchHeader hdr{};
    hdr.magic = NM_COMMAND_BATCH_MAGIC;
    hdr.abi_major = NM_COMMAND_BATCH_ABI_MAJOR;
    hdr.abi_minor = NM_COMMAND_BATCH_ABI_MINOR;
    hdr.header_bytes = sizeof(hdr);
    hdr.feature_bits = 1;
    hdr.backend_kind = NM_BACKEND_LINUX_MSM;
    hdr.flags = NM_BATCH_FLAG_RELEASE_NO_SAMPLING;
    hdr.address_space_generation = 1;
    hdr.batch_id = 1;
    hdr.command_count = 1;
    hdr.resource_count = 2;
    hdr.reloc_count = 2;
    uint32_t off = sizeof(hdr);
    hdr.commands_offset = off;
    hdr.commands_bytes = sizeof(c);
    off += hdr.commands_bytes;
    hdr.resources_offset = off;
    hdr.resources_bytes = sizeof(NmResourceDescriptor) * 2;
    off += hdr.resources_bytes;
    hdr.relocs_offset = off;
    hdr.relocs_bytes = sizeof(rels);
    off += hdr.relocs_bytes;
    hdr.fences_offset = off;
    hdr.payload_offset = off;
    hdr.total_bytes = off;
    std::vector<uint8_t> batch(off, 0);
    std::memcpy(batch.data(), &hdr, sizeof(hdr));
    std::memcpy(batch.data() + hdr.commands_offset, &c, sizeof(c));
    std::memcpy(batch.data() + hdr.resources_offset, ress.data(), hdr.resources_bytes);
    std::memcpy(batch.data() + hdr.relocs_offset, rels, sizeof(rels));
    const uint32_t crc = nm_command_batch_compute_checksum(batch.data(), batch.size());
    std::memcpy(batch.data() + offsetof(NmCommandBatchHeader, checksum), &crc, sizeof(crc));

    nm::pm4::IbLimits limits{};
    limits.chip_id = NM_ADRENO740_CHIP_ID;
    nm::pm4::SegmentedBatch out;
    if (nm::pm4::emit_command_batch(batch.data(), batch.size(), 1, limits, out) != NM_EMIT_OK ||
        out.segments.size() != 1) {
        return false;
    }
    words = out.words;
    return true;
}

// The one index where `a` and `b` differ, or -1 (none or several).
// A `pub const NAME: [u32; N]` of `words`, nine to a line, as rustfmt lays them out (max_width 120), so `cargo fmt`
// keeps the file as generated.
void print_words(const char *name, const std::vector<uint32_t> &words) {
    std::printf("pub const %s: [u32; %zu] = [\n", name, words.size());
    for (size_t i = 0; i < words.size(); i += 9) {
        std::printf("   ");
        for (size_t k = i; k < words.size() && k < i + 9; ++k) {
            std::printf(" 0x%08x,", words[k]);
        }
        std::printf("\n");
    }
    std::printf("];\n");
}

int only_difference(const std::vector<uint32_t> &a, const std::vector<uint32_t> &b, std::vector<int> &all) {
    int at = -1;
    for (size_t i = 0; i < a.size(); ++i) {
        if (a[i] != b[i]) {
            all.push_back(int(i));
            at = int(i);
        }
    }
    return at;
}

}  // namespace

int main() {
    const uint64_t src0 = 0x0000000100000000ULL, dst0 = 0x0000000200000000ULL;
    const uint64_t src1 = 0x0000000f23456000ULL, dst1 = 0x0000000e87654000ULL;
    std::vector<uint32_t> base, src_moved, dst_moved, turned;
    if (!emit(1, src0, dst0, base) || !emit(1, src1, dst0, src_moved) || !emit(1, src0, dst1, dst_moved) ||
        !emit(3, src0, dst0, turned)) {
        std::fprintf(stderr, "rotblit: the emitter refused the copy\n");
        return 1;
    }
    if (src_moved.size() != base.size() || dst_moved.size() != base.size() || turned.size() != base.size()) {
        std::fprintf(stderr, "rotblit: the word count depends on the inputs\n");
        return 1;
    }
    std::vector<int> src_at, dst_at, turn_at;
    only_difference(base, src_moved, src_at);
    only_difference(base, dst_moved, dst_at);
    only_difference(base, turned, turn_at);
    // Each address is a low and a high word in a row; the turn sits in the two A2D control registers.
    if (src_at.size() != 2 || src_at[1] != src_at[0] + 1 || dst_at.size() != 2 || dst_at[1] != dst_at[0] + 1 ||
        base[src_at[0]] != uint32_t(src0) || base[src_at[1]] != uint32_t(src0 >> 32) ||
        base[dst_at[0]] != uint32_t(dst0) || base[dst_at[1]] != uint32_t(dst0 >> 32) || turn_at.size() != 2) {
        std::fprintf(stderr, "rotblit: unexpected places for the addresses or the turn\n");
        return 1;
    }
    for (int at : turn_at) {
        if ((base[at] & 7u) != 1u || (turned[at] & 7u) != 3u || (base[at] & ~7u) != (turned[at] & ~7u)) {
            std::fprintf(stderr, "rotblit: the turn is not the low bits of word %d\n", at);
            return 1;
        }
    }

    // The same copy from a compressed framebuffer: the same words but for the source's two addresses (its pixels
    // and its flags), the panel buffer's address and the turn in the same places.
    std::vector<uint32_t> ubase, usrc_moved, udst_moved, uturned;
    if (!emit(1, src0, dst0, ubase, true) || !emit(1, src1, dst0, usrc_moved, true) ||
        !emit(1, src0, dst1, udst_moved, true) || !emit(3, src0, dst0, uturned, true) ||
        usrc_moved.size() != ubase.size() || udst_moved.size() != ubase.size() || uturned.size() != ubase.size()) {
        std::fprintf(stderr, "rotblit: the emitter refused the compressed copy, or its size depends on the inputs\n");
        return 1;
    }
    std::vector<int> usrc_at, udst_at, uturn_at;
    only_difference(ubase, usrc_moved, usrc_at);
    only_difference(ubase, udst_moved, udst_at);
    only_difference(ubase, uturned, uturn_at);
    int pixels_at = -1, flags_at = -1;
    if (usrc_at.size() == 4 && usrc_at[1] == usrc_at[0] + 1 && usrc_at[3] == usrc_at[2] + 1) {
        for (int k : {0, 2}) {
            const uint64_t v = uint64_t(ubase[usrc_at[k]]) | (uint64_t(ubase[usrc_at[k + 1]]) << 32);
            if (v == src0 + kUbwcPixels) pixels_at = usrc_at[k];
            if (v == src0) flags_at = usrc_at[k];
        }
    }
    if (pixels_at < 0 || flags_at < 0 || udst_at != dst_at || uturn_at != turn_at) {
        std::fprintf(stderr, "rotblit: unexpected places in the compressed copy\n");
        return 1;
    }

    std::printf("// SPDX-License-Identifier: GPL-3.0-or-later\n\n");
    std::printf("//! Generated by gen/rotblit_words.cpp from NativeMetal V2's A740 emitter (checked by tests/rotblit.rs):\n");
    std::printf("//! the PM4 words of one quarter-turn 2D-engine copy of a %ux%u linear BGRA8 framebuffer into a %ux%u\n",
                kSrcW, kSrcH, kDstW, kDstH);
    std::printf("//! linear RGBA8 panel buffer, and the places of its turn and addresses. Do not edit.\n\n");
    std::printf("pub const SRC_WIDTH: u32 = %u;\npub const SRC_HEIGHT: u32 = %u;\npub const SRC_STRIDE: u32 = %u;\n",
                kSrcW, kSrcH, kSrcStride);
    std::printf("pub const DST_WIDTH: u32 = %u;\npub const DST_HEIGHT: u32 = %u;\npub const DST_STRIDE: u32 = %u;\n",
                kDstW, kDstH, kDstStride);
    std::printf("/// The low and high words of the framebuffer's GPU address.\npub const SRC_AT: usize = %d;\n",
                src_at[0]);
    std::printf("/// The low and high words of the panel buffer's GPU address.\npub const DST_AT: usize = %d;\n",
                dst_at[0]);
    std::printf("/// The words whose low three bits are the turn (`a6xx_rotation`: 1 a quarter, 3 three quarters).\n");
    std::printf("pub const TURN_AT: [usize; 2] = [%d, %d];\n", turn_at[0], turn_at[1]);
    std::printf("/// The words for a quarter turn from GPU address 0x%llx into 0x%llx.\n",
                (unsigned long long)src0, (unsigned long long)dst0);
    print_words("WORDS", base);
    std::printf("/// Where a compressed (UBWC 4) framebuffer's pixels start, and its size: V2 lays out a %ux%u BGRA8 surface\n",
                kSrcW, kSrcH);
    std::printf("/// with its flags first, at the same pitch.\n");
    std::printf("pub const UBWC_PIXELS: u64 = %llu;\npub const UBWC_BYTES: u64 = %llu;\n",
                (unsigned long long)kUbwcPixels, (unsigned long long)kUbwcBytes);
    std::printf("/// In [`WORDS_UBWC`]: the low and high words of its pixels' and of its flags' GPU addresses (the panel\n");
    std::printf("/// buffer's and the turn are where they are in [`WORDS`]).\n");
    std::printf("pub const UBWC_PIXELS_AT: usize = %d;\npub const UBWC_FLAGS_AT: usize = %d;\n", pixels_at, flags_at);
    std::printf("/// The words for a quarter turn from a compressed framebuffer at GPU address 0x%llx into 0x%llx.\n",
                (unsigned long long)src0, (unsigned long long)dst0);
    print_words("WORDS_UBWC", ubase);
    return 0;
}
