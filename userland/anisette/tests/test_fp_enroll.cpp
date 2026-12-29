
#include "redwood_fp_enroll.h"
#include "redwood_fp_enroll_assets.h"
#include "kb_vecs.h"

#include <mbedtls/aes.h>
#include <mbedtls/md5.h>
#include <mbedtls/sha1.h>

#include <algorithm>
#include <bit>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

using namespace rw_fp_enroll;
using namespace rw_fp_enroll_assets;

static void test_hmac_sha1(const uint8_t *key, size_t klen,
                           const uint8_t *msg, size_t mlen, uint8_t out[20]) {
    uint8_t kblk[64] = {};
    if (klen > 64u) {
        mbedtls_sha1(key, klen, kblk);
    } else {
        memcpy(kblk, key, klen);
    }
    uint8_t ipad[64], opad[64];
    for (int i = 0; i < 64; i++) {
        ipad[i] = static_cast<uint8_t>(kblk[i] ^ 0x36u);
        opad[i] = static_cast<uint8_t>(kblk[i] ^ 0x5cu);
    }
    std::vector<uint8_t> inner(64u + mlen);
    memcpy(inner.data(), ipad, 64u);
    if (mlen > 0u) memcpy(inner.data() + 64u, msg, mlen);
    uint8_t ih[20];
    mbedtls_sha1(inner.data(), inner.size(), ih);
    uint8_t outer[84];
    memcpy(outer, opad, 64u);
    memcpy(outer + 64u, ih, 20u);
    mbedtls_sha1(outer, 84u, out);
}

static std::vector<uint8_t> from_hex(const char *s) {
    size_t n = strlen(s);
    assert(n % 2 == 0);
    std::vector<uint8_t> out(n / 2);
    for (size_t i = 0; i < out.size(); i++) {
        unsigned v = 0;
        assert(sscanf(s + 2 * i, "%2x", &v) == 1);
        out[i] = static_cast<uint8_t>(v);
    }
    return out;
}

static uint32_t read_be32(const uint8_t *p) {
    return (uint32_t(p[0]) << 24) | (uint32_t(p[1]) << 16) | (uint32_t(p[2]) << 8) | p[3];
}
static void write_be32(uint8_t *p, uint32_t v) {
    p[0] = uint8_t(v >> 24);
    p[1] = uint8_t(v >> 16);
    p[2] = uint8_t(v >> 8);
    p[3] = uint8_t(v);
}

static uint32_t decode_store_scalar(const uint8_t *p) {
    uint32_t enc = read_be32(p);
    uint32_t w = enc >> 27;
    if (w == 0 || w > 31) return 0xffffffffu;
    return enc & ((1u << w) - 1u);
}

// Deterministic xorshift64* PRNG for reproducible synthetic SIDB tests
struct DetRng {
    uint64_t s = 0x9e3779b97f4a7c15ULL;
    explicit DetRng(uint64_t seed) : s(seed ? seed : 1ULL) {}
    uint8_t next_u8() {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        return static_cast<uint8_t>((s * 0x2545F4914F6CDD1DULL) >> 56);
    }
    void fill(uint8_t *dst, size_t n) {
        for (size_t i = 0; i < n; i++) dst[i] = next_u8();
    }
};

// Mirrors appleseum sidb.TreeMaskByte + writeScalar + BuildAccountTree + BuildContainer
static uint8_t test_tree_mask_byte(size_t offset) {
    return kSidbTags[272u + ((offset + 12u) % 16u)];
}

static void write_scalar(uint8_t *dst, size_t len, uint32_t value, unsigned prefix_bits) {
    unsigned width = (value == 0u) ? 1u : static_cast<unsigned>(std::bit_width(value));
    assert(width <= len * 8u - prefix_bits);
    unsigned shift = static_cast<unsigned>(len * 8u) - prefix_bits;
    uint32_t word = 0u;
    for (size_t i = 0; i < len; i++) word = (word << 8) | dst[i];
    uint32_t pmask = ((1u << prefix_bits) - 1u) << shift;
    uint32_t vmask = (1u << width) - 1u;
    word &= ~(pmask | vmask);
    word |= (width << shift) | value;
    for (size_t i = len; i-- > 0;) {
        dst[i] = static_cast<uint8_t>(word & 0xffu);
        word >>= 8;
    }
}

struct WriteNode {
    int tag;
    uint32_t id;
    bool raw_id;
    std::vector<uint8_t> payload;
    std::vector<WriteNode> children;
};

static std::vector<uint8_t> encode_sidb_node(const WriteNode &node, const uint32_t codes[44], DetRng &rng) {
    std::vector<uint8_t> content = node.payload;
    for (const auto &ch : node.children) {
        auto part = encode_sidb_node(ch, codes, rng);
        content.insert(content.end(), part.begin(), part.end());
    }
    size_t length = 20u + content.size();
    std::vector<uint8_t> out(length);
    rng.fill(out.data(), out.size());
    write_scalar(out.data(), 4u, static_cast<uint32_t>(length), 5u);
    write_be32(out.data() + 4, codes[node.tag]);
    if (node.raw_id) {
        write_be32(out.data() + 8, node.id);
    } else {
        write_scalar(out.data() + 8, 4u, node.id, 5u);
    }
    write_scalar(out.data() + 14, 2u, static_cast<uint32_t>(node.children.size()), 4u);
    if (node.tag == 1 || node.tag == 9) {
        for (size_t off = 0; off < node.payload.size(); off += 4u) {
            uint32_t v = read_be32(node.payload.data() + off);
            write_scalar(out.data() + 20u + off, 4u, v, 5u);
        }
        if (content.size() > node.payload.size()) {
            memcpy(out.data() + 20u + node.payload.size(),
                   content.data() + node.payload.size(),
                   content.size() - node.payload.size());
        }
    } else if (!content.empty()) {
        memcpy(out.data() + 20u, content.data(), content.size());
    }
    return out;
}

static std::vector<uint8_t> build_synthetic_sidb_container(
    const uint8_t hw6[6], uint32_t user_id, uint32_t key_id, const uint8_t model_key[16], DetRng &rng) {
    // 1. Encrypt model_key under ClassKey(hw6, user_id, key_id) and invert affine word mask
    uint8_t ckey[16], enc[16];
    assert(detail::sidb_class_key(hw6, user_id, key_id, ckey));
    mbedtls_aes_context ac;
    mbedtls_aes_init(&ac);
    assert(mbedtls_aes_setkey_enc(&ac, ckey, 128) == 0);
    assert(mbedtls_aes_crypt_ecb(&ac, MBEDTLS_AES_ENCRYPT, model_key, enc) == 0);
    mbedtls_aes_free(&ac);

    static constexpr uint32_t kWordBias = 0xfe063531u;
    static constexpr uint32_t kWordScaleInv = 0x01ef2effu; // inv of 0xa46fd0ff mod 2^32
    std::vector<uint8_t> key_val(16);
    for (int w = 0; w < 4; w++) {
        uint32_t v = read_be32(enc + 4 * w);
        write_be32(key_val.data() + 4 * w, (v - kWordBias) * kWordScaleInv);
    }

    auto make_ver = [](uint8_t last) {
        std::vector<uint8_t> v(16, 0);
        write_be32(v.data() + 4, 1u);
        write_be32(v.data() + 12, last);
        return v;
    };
    std::vector<uint8_t> type110(4);
    write_be32(type110.data(), 110u);

    std::vector<uint8_t> guid8(8), dev56(56), ksig128(128), integ20(20), rand16(16);
    rng.fill(guid8.data(), guid8.size());
    rng.fill(dev56.data(), dev56.size());
    rng.fill(ksig128.data(), ksig128.size());
    rng.fill(integ20.data(), integ20.size());
    rng.fill(rand16.data(), rand16.size());

    uint32_t user_word = (user_id - kWordBias) * kWordScaleInv;
    WriteNode root{0, 1, false, {}, {
        {1, 1, false, make_ver(1), {}},
        {2, 1, false, {}, {
            {3, 1, false, {}, {{4, 1, false, guid8, {}}}},
            {5, user_word, true, {}, {
                {19, 1, false, dev56, {}},
                {1, 1, false, make_ver(2), {}},
                {7, key_id, false, {}, {
                    {8, 1, false, key_val, {}},
                    {9, 1, false, type110, {}},
                    {12, 1, false, ksig128, {}},
                }},
            }},
            {13, 1, false, {}, {
                {14, 1, false, integ20, {}},
                {15, 1, false, rand16, {}},
            }},
        }},
    }};

    uint32_t codes[44];
    assert(detail::sidb_tag_codes(hw6, codes));
    auto unmasked = encode_sidb_node(root, codes, rng);
    size_t cursor = static_cast<size_t>(detail::sidb_root_cursor(hw6));
    size_t total = (cursor + unmasked.size() + 15u) & ~size_t(15u);
    std::vector<uint8_t> tree(total);
    rng.fill(tree.data(), tree.size());
    for (size_t i = 0; i < unmasked.size(); i++) {
        tree[cursor + i] = static_cast<uint8_t>(unmasked[i] ^ test_tree_mask_byte(cursor + i));
    }

    // 2. Find a bounded valid outer codec using detail::sidb_derive_outer
    std::vector<uint8_t> codec;
    std::vector<uint8_t> source;
    int codec_bytes = 0, selected_slot = 0;
    for (int attempt = 0; attempt < 4096; attempt++) {
        std::vector<uint8_t> probe(4u + 373u + 16u + 16u);
        write_be32(probe.data(), 0x0007000bu);
        rng.fill(probe.data() + 4, 373u);
        std::string derr;
        if (detail::sidb_derive_outer(probe.data(), probe.size(), hw6, source, &codec_bytes, &selected_slot, &derr)) {
            codec.assign(probe.begin() + 4, probe.begin() + 4 + codec_bytes);
            break;
        }
    }
    assert(!codec.empty() && codec_bytes >= 14);

    // 3. Encrypt body with DeriveBodyKey(source, selected_slot) + authenticate
    const uint8_t *state_key = kSidbBodyCrypto + 0;
    const uint8_t *state_iv = kSidbBodyCrypto + 16;
    const uint8_t *sel_key = kSidbBodyCrypto + 32;
    const uint8_t *out_mask = kSidbBodyCrypto + 48;
    const uint8_t *in_chain_xor = kSidbBodyCrypto + 64;

    size_t blen = 16u * static_cast<size_t>(selected_slot + 1);
    std::vector<uint8_t> sbuf(blen);
    for (size_t i = 0; i < blen; i++) sbuf[i] = static_cast<uint8_t>(source[32u + i] ^ 0x1bu);
    uint8_t iv_tmp[16];
    memcpy(iv_tmp, state_iv, 16u);
    mbedtls_aes_init(&ac);
    assert(mbedtls_aes_setkey_enc(&ac, state_key, 128) == 0);
    assert(mbedtls_aes_crypt_cbc(&ac, MBEDTLS_AES_ENCRYPT, blen, iv_tmp, sbuf.data(), sbuf.data()) == 0);
    mbedtls_aes_free(&ac);

    uint8_t body_key[16];
    mbedtls_aes_init(&ac);
    assert(mbedtls_aes_setkey_enc(&ac, sel_key, 128) == 0);
    assert(mbedtls_aes_crypt_ecb(&ac, MBEDTLS_AES_ENCRYPT, sbuf.data() + blen - 16u, body_key) == 0);
    mbedtls_aes_free(&ac);

    std::vector<uint8_t> enc_body = tree;
    uint8_t block_mask[16];
    for (int i = 0; i < 16; i++) block_mask[i] = static_cast<uint8_t>(out_mask[i] ^ in_chain_xor[i]);
    for (size_t i = 0; i < enc_body.size(); i++) enc_body[i] ^= block_mask[i % 16u];
    memcpy(iv_tmp, in_chain_xor, 16u);
    mbedtls_aes_init(&ac);
    assert(mbedtls_aes_setkey_enc(&ac, body_key, 128) == 0);
    assert(mbedtls_aes_crypt_cbc(&ac, MBEDTLS_AES_ENCRYPT, enc_body.size(), iv_tmp, enc_body.data(), enc_body.data()) == 0);
    mbedtls_aes_free(&ac);

    std::vector<uint8_t> container(4u + codec.size() + enc_body.size() + 16u);
    write_be32(container.data(), 0x0007000bu);
    memcpy(container.data() + 4u, codec.data(), codec.size());
    memcpy(container.data() + 4u + codec.size(), enc_body.data(), enc_body.size());

    uint8_t auth_key[16], digest[16], tag[16];
    for (int i = 0; i < 16; i++) auth_key[i] = static_cast<uint8_t>(source[i] ^ 0x1bu);
    assert(mbedtls_md5(container.data(), container.size() - 16u, digest) == 0);
    mbedtls_aes_init(&ac);
    assert(mbedtls_aes_setkey_enc(&ac, auth_key, 128) == 0);
    assert(mbedtls_aes_crypt_ecb(&ac, MBEDTLS_AES_ENCRYPT, digest, tag) == 0);
    mbedtls_aes_free(&ac);
    memcpy(container.data() + container.size() - 16u, tag, 16u);
    return container;
}

static std::vector<uint8_t> wrap_sidb_into_keybag(
    const std::vector<uint8_t> &sidb, const uint8_t payload[52], const uint8_t hw6[6], uint64_t dsid) {
    uint8_t seed[16], skey[16];
    assert(detail::derive_keybag_seed(payload, hw6, dsid, seed));
    assert(detail::derive_keybag_session_key(seed, skey));

    size_t raw_len = 1u + 4u + 4u + 4u + sidb.size() + 20u;
    size_t pad_len = (16u - (raw_len % 16u)) % 16u;
    std::vector<uint8_t> plain(raw_len + pad_len, 0u);
    plain[0] = static_cast<uint8_t>(pad_len);
    memcpy(plain.data() + 1, kKeybagCrypto + 48, 4u);
    write_be32(plain.data() + 9, static_cast<uint32_t>(sidb.size()));
    memcpy(plain.data() + 13, sidb.data(), sidb.size());
    test_hmac_sha1(kKeybagCrypto + 32, 16u, plain.data() + 1, 12u + sidb.size(), plain.data() + 13u + sidb.size());

    std::vector<uint8_t> kb(8u + plain.size(), 0u);
    memcpy(kb.data(), kKeybagCrypto + 56, 4u);
    kb[4] = 0xde; kb[5] = 0xad; kb[6] = 0xbe; kb[7] = 0xef;
    uint8_t iv[16];
    memcpy(iv, kKeybagCrypto + 16, 16u);
    mbedtls_aes_context ac;
    mbedtls_aes_init(&ac);
    assert(mbedtls_aes_setkey_enc(&ac, skey, 128) == 0);
    assert(mbedtls_aes_crypt_cbc(&ac, MBEDTLS_AES_ENCRYPT, plain.size(), iv, plain.data(), kb.data() + 8u) == 0);
    mbedtls_aes_free(&ac);
    return kb;
}

int main() {
    // 1. All 32 appleseum kbsync golden vectors + negative checks
    for (size_t i = 0; i < kKbVecCount; i++) {
        std::vector<uint8_t> pt;
        bool ok = detail::kbsync_verify_packet(kKbVecs[i].blob, kKbVecs[i].len, kKbVecs[i].hw, kKbVecs[i].dsid, &pt);
        if (!ok) {
            fprintf(stderr, "FAIL kbsync golden vector #%zu\n", i);
            return 1;
        }
        assert(!detail::kbsync_verify_packet(kKbVecs[i].blob, kKbVecs[i].len, kKbVecs[i].hw, kKbVecs[i].dsid + 1, nullptr));
        uint8_t bad_hw[6]; memcpy(bad_hw, kKbVecs[i].hw, 6); bad_hw[0] ^= 1;
        assert(!detail::kbsync_verify_packet(kKbVecs[i].blob, kKbVecs[i].len, bad_hw, kKbVecs[i].dsid, nullptr));
    }
    printf("[PASS] 1. All %zu appleseum kbsync golden vectors + negative checks\n", kKbVecCount);

    // 2. Store type-2 derive_machine_authorize packet geometry + payload binding
    {
        uint8_t hw[6] = {0x02, 0x11, 0x22, 0x33, 0x44, 0x55};
        uint64_t dsid = 0xfffffffffffffffeULL;
        uint8_t pkt[212], payload[52];
        std::string err;
        assert(derive_machine_authorize(hw, dsid, pkt, payload, &err));
        std::vector<uint8_t> pt;
        assert(detail::kbsync_verify_packet(pkt, sizeof(pkt), hw, dsid, &pt));
        assert(pt.size() == 176u);
        assert(read_be32(pt.data()) == 156u);
        for (size_t z = 160; z < 176; z++) assert(pt[z] == 0u);
        const uint8_t *msg = pt.data() + 4;
        const uint8_t exp_hdr[24] = {6,8,1,0,0,0,0,0,0,0,0,1,0,0,0,0,0,0,0,2,0,0,0,0x74};
        assert(memcmp(msg, exp_hdr, 24) == 0);
        assert(msg[24] == 1);
        assert(decode_store_scalar(msg + 25) == 6);
        const uint32_t exp_tags[6] = {0x184be410u, 0x92da105cu, 0x1b94cbe1u, 0xe403dd27u, 0xb4f8409au, 0x48223fa7u};
        const uint32_t exp_sz[6] = {1, 52, 1, 1, 4, 4};
        size_t cur = 29;
        for (int f = 0; f < 6; f++) {
            assert(read_be32(msg + cur) == exp_tags[f]);
            assert(decode_store_scalar(msg + cur + 4) == exp_sz[f]);
            cur += 8;
            if (f == 1) assert(memcmp(msg + cur, payload, 52) == 0);
            cur += exp_sz[f];
        }
        assert(cur == 140u);
    }
    printf("[PASS] 2. Store type-2 derive_machine_authorize packet geometry + payload binding\n");

    // 3. All 3 appleseum keybag DeriveHardwareSeed + DeriveSeed golden vectors
    struct SeedCase { const char *p; const char *hw; uint64_t dsid; const char *blk0; const char *seed; };
    const SeedCase sc[3] = {
        {"4d180f615944da45892df436d98fa51d2568cc191fa80036e17fbe021e6b8790ed095b8a705f856732e839cf07671416a16a87da", "a79ffb8e01a0", 123456789ULL, "a2b49060bd67d4e1690a7bffa6c5aa99", "5f2c5e1b9755b4bd8782ea9cdb9d3f83"},
        {"57bab87273f1598bfecb39e71e366994b458ec855b90234076e79b0b613164a5369c847d956c03cd5b64037f83b4e42b48c1fe15", "2826269dce72", 987654321ULL, "6475b416ded8c8a8b73dedb22125ff3c", "75177ef89956970645e7a3f447862942"},
        {"2bb04885b1eaecd1a08c9b70add2118c52ce2126ddb4e4d53d8280b1144fbc15a942c1f813ac30d41838b3a4dd8c3b5193053e0a", "a0127a832d0e", 42ULL,        "d7a836f4490a3cebd4c67944b21eef28", "333046f7b5a2617ec19491a36b0ead90"},
    };
    for (int i = 0; i < 3; i++) {
        auto p = from_hex(sc[i].p), hw = from_hex(sc[i].hw), wblk = from_hex(sc[i].blk0), wseed = from_hex(sc[i].seed);
        uint8_t gblk[16], gseed[16];
        assert(detail::derive_hardware_seed(p.data(), hw.data(), gblk));
        assert(memcmp(gblk, wblk.data(), 16) == 0);
        assert(detail::derive_keybag_seed(p.data(), hw.data(), sc[i].dsid, gseed));
        assert(memcmp(gseed, wseed.data(), 16) == 0);
    }
    printf("[PASS] 3. All 3 keybag DeriveHardwareSeed + DeriveSeed golden vectors\n");

    // 4. All 3 keybag DeriveSessionKey + DecryptBody golden vectors
    const char *sk_in[3]  = {"8b9f9ba0483b77515e7604fae46b915a", "eed3458028cb208fca429814b4381d2b", "c250a23a7fc26ea2c78ef051898cb35e"};
    const char *sk_out[3] = {"671dd070642b6cd515ce1b97a573e3db", "dcbc2aa0eed9b5db022e16d5323aed3c", "65782257b7659d3e94ac5c50c11fe7c8"};
    for (int i = 0; i < 3; i++) {
        auto in = from_hex(sk_in[i]), want = from_hex(sk_out[i]);
        uint8_t got[16];
        assert(detail::derive_keybag_session_key(in.data(), got));
        assert(memcmp(got, want.data(), 16) == 0);
    }
    struct DecCase { const char *k; const char *ct; const char *pt; };
    const DecCase dc[3] = {
        {"55bef55f5330ed86e1007eb112b42063", "3a280ef9406e46d9883cee8f7342bc26", "3f79d56191e5abb2a36aa8d64b161b3d"},
        {"016e681d0ed5d7874484488798b143da", "d0a40d171cc6a6169edd552540ff363602c0d2a94851e269e8248a57c5311a9782cf74e7305d72267578f07b797502ab", "816f7d8da7aac46b0dcbf7c78d0cdd40d4a2149269dbda61f82298e86f281746f79763b704a185892a0848ef6fdbb27a"},
        {"af64851c9e03a567312daef578c68e93", "449bfd011982e472d611c5445d380d74d5b35e16cb6b68f278794142470925b018e72cdcb86cb9d6f581c1dfa5c72e46f24a0edf32c3b7f09f4f1aaa1435f152b3275521bae4c677062cb5e7a6e3ecb8", "9b90e1551ff47f235201fb177fb3898c5b525d9b5749a5f2de3f048391f59cda6435bff7bd6a44fe09358cc24d186d24a57a17552310e874fe1f717b36d69226ec54de430cde082641c9224203763d14"},
    };
    for (int i = 0; i < 3; i++) {
        auto k = from_hex(dc[i].k), ct = from_hex(dc[i].ct), wpt = from_hex(dc[i].pt);
        std::vector<uint8_t> gpt;
        assert(detail::decrypt_keybag_body(k.data(), ct.data(), ct.size(), gpt));
        assert(gpt == wpt);
    }
    printf("[PASS] 4. All 3 keybag DeriveSessionKey + DecryptBody golden vectors\n");

    // 5. Synthetic keybag Import round-trip + tamper rejection
    {
        auto p = from_hex(sc[0].p), hw = from_hex(sc[0].hw);
        uint64_t dsid = 123456789ULL;
        std::vector<uint8_t> inner_sidb(kKeybagCrypto + 52, kKeybagCrypto + 56);
        const char *tag = "synthetic-sidb";
        inner_sidb.insert(inner_sidb.end(), tag, tag + strlen(tag));
        auto kb = wrap_sidb_into_keybag(inner_sidb, p.data(), hw.data(), dsid);

        std::vector<uint8_t> got_sidb;
        std::string err;
        assert(import_keybag(kb.data(), kb.size(), p.data(), hw.data(), dsid, got_sidb, &err));
        assert(got_sidb == inner_sidb);
        kb.back() ^= 1u;
        assert(!import_keybag(kb.data(), kb.size(), p.data(), hw.data(), dsid, got_sidb, &err));
    }
    printf("[PASS] 5. Synthetic keybag Import round-trip + tamper rejection\n");

    // 6. SIDB RootCursor range & determinism
    for (int s = 0; s < 32; s++) {
        uint8_t hw[6] = {uint8_t(s), uint8_t(s*3), uint8_t(s*7), uint8_t(s+11), uint8_t(s*13), uint8_t(s^0x5a)};
        int c1 = detail::sidb_root_cursor(hw);
        int c2 = detail::sidb_root_cursor(hw);
        assert(c1 == c2 && c1 >= 1 && c1 <= 12);
    }
    printf("[PASS] 6. SIDB RootCursor range & determinism\n");

    // 7. End-to-end synthetic SIDB -> keybag -> unwrap_keybag_to_keys -> credential == model_key ^ 0x30
    {
        const uint8_t hw6[6] = {0x02, 0x19, 0x28, 0x37, 0x46, 0x55};
        const uint64_t dsid = 112233445566ULL;
        const uint32_t want_user = 0x12345678u;
        const uint32_t want_key_id = 777123u;
        const uint8_t want_model_key[16] = {1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16};
        uint8_t kbsync[kStoreKbsyncBytes], payload[kSessionPayloadBytes];
        std::string err;
        assert(derive_machine_authorize(hw6, dsid, kbsync, payload, &err));

        DetRng rng(7);
        auto sidb = build_synthetic_sidb_container(hw6, want_user, want_key_id, want_model_key, rng);
        auto kb = wrap_sidb_into_keybag(sidb, payload, hw6, dsid);

        EnrollResult res;
        if (!unwrap_keybag_to_keys(kb.data(), kb.size(), payload, hw6, dsid, res, &err)) {
            fprintf(stderr, "FAIL Test 7 unwrap_keybag_to_keys: %s\n", err.c_str());
            return 1;
        }
        assert(res.user_id == want_user);
        assert(res.keys.size() == 1u);
        assert(res.keys[0].key_id == want_key_id);
        assert(memcmp(res.keys[0].model_key, want_model_key, 16u) == 0);
        for (int b = 0; b < 16; b++) {
            assert(res.keys[0].credential[b] == static_cast<uint8_t>(want_model_key[b] ^ 0x30u));
        }

        // Negative: tampered SIDB outer auth tag must be rejected
        auto bad_sidb = sidb;
        bad_sidb.back() ^= 1u;
        EnrollResult bad_res;
        assert(!extract_sidb_keys(bad_sidb.data(), bad_sidb.size(), hw6, bad_res, &err));

        // Negative: wrong hardware ID must be rejected
        uint8_t bad_hw[6];
        memcpy(bad_hw, hw6, 6u);
        bad_hw[5] ^= 1u;
        assert(!unwrap_keybag_to_keys(kb.data(), kb.size(), payload, bad_hw, dsid, bad_res, &err));
        assert(!extract_sidb_keys(sidb.data(), sidb.size(), bad_hw, bad_res, &err));

        res.clear();
        assert(res.user_id == 0u && res.keys.empty());
    }
    printf("[PASS] 7. End-to-end synthetic SIDB + keybag -> unwrap_keybag_to_keys (credential == model_key^0x30) + tamper checks\n");
    return 0;
}
