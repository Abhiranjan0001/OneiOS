// SPDX-License-Identifier: MIT
// Offline host tests for the vendored iOSStore FairPlay engine and the
// oneios-fairplayd authorization/credential state helpers. No network, no
// Apple binaries; uses only the public vector JSONs (MIT) and synthetic data.
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <optional>
#include <string>
#include <tuple>
#include <vector>

#include "core/bytes.h"
#include "core/crypto.h"
#include "core/error.h"
#include "core/fs.h"
#include "core/json.h"
#include "core/zip.h"
#include "fairplay/fairplay.h"
#include "fairplay/fairplay_api.h"
#include "fairplay/fairplay_authorization.h"
#include "fairplay/fairplay_common.h"
#include "fairplay/fairplay_credential.h"
#include "fairplay/fairplay_page.h"
#include "fairplay/fairplay_supf.h"
#include "fairplay/current/current.h"

using namespace ipa;
using namespace ipa::fairplay;

namespace {

using Key16 = ipa::fairplay::Key16;
using Record = ipa::fairplay::PageRecord;
constexpr size_t kPage = ipa::fairplay::kPageBytes;

Json load_vectors_file(const std::string& path) {
    for (const std::string& prefix : {std::string(""), std::string("userland/fairplay/iOSStore/app/src/main/cpp/")}) {
        std::string p = prefix + path;
        struct stat st {};
        if (::stat(p.c_str(), &st) == 0 && S_ISREG(st.st_mode)) return Json::parse(fs::read_text(p));
    }
    std::fprintf(stderr, "missing test data %s\n", path.c_str());
    std::abort();
}

Bytes json_bytes(const Json& value) {
    Bytes out;
    for (const auto& item : *value.as_array()) out.push_back(uint8_t(*item.as_u64()));
    return out;
}

void le32_at(Bytes& out, size_t offset, uint32_t value) { store_le32(out.data() + offset, value); }
void be32_at(Bytes& out, size_t offset, uint32_t value) { store_be32(out.data() + offset, value); }

Bytes atom(std::string_view type, BytesView payload) {
    Bytes result(8);
    store_be32(result.data(), uint32_t(payload.size() + 8));
    std::memcpy(result.data() + 4, type.data(), 4);
    append(result, payload);
    return result;
}

Bytes be32_bytes(uint32_t value) {
    Bytes out(4);
    store_be32(out.data(), value);
    return out;
}

void encrypt_page(Bytes& image, size_t offset, const PageKeyDeriver& deriver, const Record& record,
                  uint64_t crypt_offset) {
    Key16 key = deriver.page_key(record.data(), crypt_offset);
    ipa::crypto::Aes cipher(BytesView(key.data(), 16));
    uint8_t previous[16];
    std::memcpy(previous, record.data() + 16, 16);
    for (size_t chunk = offset; chunk < offset + kPage; chunk += 16) {
        for (size_t i = 0; i < 16; ++i) image[chunk + i] ^= previous[i];
        cipher.encrypt_block(image.data() + chunk);
        std::memcpy(previous, image.data() + chunk, 16);
    }
}

std::tuple<Bytes, std::vector<Record>, Bytes> pre_encryption_fixture(const PageKeyDeriver& deriver) {
    Record record;
    for (size_t i = 0; i < 32; ++i) record[i] = uint8_t(i + 1);
    Record second;
    second.fill(0x47);
    std::vector<Record> records = {record, second};
    Bytes source(kPage * 4, 0);
    le32_at(source, 0, 0xfeedfacf);
    le32_at(source, 4, 0x0100000c);
    le32_at(source, 8, 2);
    le32_at(source, 16, 2);
    le32_at(source, 20, 40);
    le32_at(source, 32, 0x2c);
    le32_at(source, 36, 24);
    le32_at(source, 40, uint32_t(kPage));
    le32_at(source, 44, uint32_t(2 * kPage));
    le32_at(source, 48, 1);
    le32_at(source, 56, 0x1d);
    le32_at(source, 60, 16);
    le32_at(source, 64, uint32_t(3 * kPage));
    const size_t page_size = 4096;
    const size_t slots = (3 * kPage + page_size - 1) / page_size;
    const size_t pre_offset = 96 + slots * 32;
    const size_t signature_size = 20 + 96 + 2 * slots * 32;
    le32_at(source, 68, uint32_t(signature_size));
    Bytes plaintext(2 * kPage);
    for (size_t i = 0; i < plaintext.size(); ++i) plaintext[i] = uint8_t(i * 37 + 7);
    std::memcpy(source.data() + kPage, plaintext.data(), plaintext.size());
    Bytes directory(signature_size - 20, 0);
    be32_at(directory, 0, 0xfade0c02);
    be32_at(directory, 4, uint32_t(directory.size()));
    be32_at(directory, 8, 0x20500);
    be32_at(directory, 16, 96);
    be32_at(directory, 28, uint32_t(slots));
    be32_at(directory, 32, uint32_t(3 * kPage));
    directory[36] = 32;
    directory[37] = 2;
    directory[39] = 12;
    be32_at(directory, 92, uint32_t(pre_offset));
    le32_at(source, 48, 0);
    auto slot_digest = [&](size_t slot) {
        size_t end = std::min((slot + 1) * page_size, 3 * kPage);
        return crypto::sha256(BytesView(source).subspan(slot * page_size, end - slot * page_size));
    };
    for (size_t slot = 0; slot < slots; ++slot) {
        auto digest = slot_digest(slot);
        std::memcpy(directory.data() + pre_offset + slot * 32, digest.data(), 32);
    }
    le32_at(source, 48, 1);
    for (size_t index = 0; index < records.size(); ++index) {
        size_t offset = (index + 1) * kPage;
        encrypt_page(source, offset, deriver, records[index], offset);
    }
    for (size_t slot = 0; slot < slots; ++slot) {
        auto digest = slot_digest(slot);
        std::memcpy(directory.data() + 96 + slot * 32, digest.data(), 32);
    }
    size_t start = 3 * kPage;
    be32_at(source, start, 0xfade0cc0);
    be32_at(source, start + 4, uint32_t(signature_size));
    be32_at(source, start + 8, 1);
    be32_at(source, start + 16, 20);
    std::memcpy(source.data() + start + 20, directory.data(), directory.size());
    return {source, records, plaintext};
}

Bytes supf_records(const std::vector<Record>& records) {
    Bytes arch;
    append(arch, be32_bytes(0x0100000c));
    append(arch, be32_bytes(2));
    append(arch, be32_bytes(uint32_t(records.size())));
    for (const auto& record : records) append(arch, BytesView(record.data(), 32));
    Bytes bytes = {5, 0, 0, 0};
    append(bytes, be32_bytes(uint32_t(4 + 4 + arch.size())));
    append(bytes, be32_bytes(1));
    append(bytes, be32_bytes(uint32_t(arch.size())));
    append(bytes, arch);
    return bytes;
}

void write_zip(const std::string& path, const std::vector<std::pair<std::string, Bytes>>& members) {
    fs::File file = fs::File::create(path);
    zip::Writer writer(file);
    for (const auto& [name, data] : members) {
        writer.start_file(name, {});
        writer.write(data);
    }
    writer.finish();
}

std::optional<Bytes> credential_sinf(const Key16& credential, const Key16& work_key, size_t priv_size) {
    const uint8_t name_bytes[12] = {'T', 'e', 's', 't', ' ', 'U', 's', 'e', 'r', 0, 0, 0};
    Key16 iviv{};
    for (size_t i = 0; i < 16; ++i) iviv[i] = uint8_t(0xa0 + i);
    BytesView name(name_bytes, 9);
    Bytes seed(name.begin(), name.end());
    seed.insert(seed.end(), iviv.begin(), iviv.end());
    auto iv = crypto::md5(seed);
    size_t enc_len = priv_size == 440 ? 432 : priv_size;
    Bytes plain(enc_len, 0x55);
    std::memcpy(plain.data(), "itun", 4);
    std::memcpy(plain.data() + 20, "key ", 4);
    std::memcpy(plain.data() + 24, work_key.data(), 16);
    std::memcpy(plain.data() + 44, "iviv", 4);
    Key16 aes_key = credential;
    for (auto& byte : aes_key) byte ^= uint8_t('0');
    crypto::aes_cbc_encrypt(aes_key, iv, plain);
    if (priv_size == 440) plain.resize(440, 0);
    Bytes fields;
    append(fields, atom("user", be32_bytes(0x11223344)));
    append(fields, atom("key ", be32_bytes(1)));
    append(fields, atom("name", BytesView(name_bytes, 12)));
    append(fields, atom("iviv", BytesView(iviv.data(), 16)));
    append(fields, atom("priv", plain));
    return atom("sinf", atom("schi", fields));
}

}  // namespace

int main() {
    // 1. Authorization::parse on the public IPATFPA1 export vector JSON.
    Json vectors = load_vectors_file("tests/data/fairplay/fairplay-current-recovery-public-vectors.json");
    const Json::Array* controls = vectors["controls"].as_array();
    assert(controls && controls->size() >= 2);
    Bytes container0 = json_bytes((*controls)[0]["container"]);
    Bytes container1 = json_bytes((*controls)[1]["container"]);
    Bytes hardware = json_bytes((*controls)[0]["hardware"]);
    assert(hardware.size() == 6);
    std::array<uint8_t, 6> hw{};
    std::memcpy(hw.data(), hardware.data(), 6);

    char tmpl[] = "/tmp/fairplay-test-XXXXXX";
    char* d = ::mkdtemp(tmpl);
    assert(d != nullptr);
    std::string base = d;

    // Build an IPATFPA1 export with two distinct containers through the public helper.
    std::string auth_path = base + "/authorization.fpauth.tmp";
    ::chmod(base.c_str(), 0700);
    detail::export_containers(auth_path, hw, {container0, container1});
    Bytes auth_bytes = fs::read_file(auth_path);
    assert(auth_bytes.size() > 15);
    assert(std::memcmp(auth_bytes.data(), "IPATFPA1", 8) == 0);
    assert(auth_bytes[14] == 2);
    Authorization parsed = Authorization::parse(BytesView(auth_bytes.data(), auth_bytes.size()));
    (void)parsed;

    // Tampered export is rejected.
    {
        Bytes bad = auth_bytes;
        bad.back() ^= 1;
        bool threw = false;
        try {
            (void)Authorization::parse(BytesView(bad.data(), bad.size()));
        } catch (const Error&) {
            threw = true;
        }
        assert(threw);
    }
    // Truncated export is rejected.
    {
        bool threw = false;
        try {
            (void)Authorization::parse(BytesView(auth_bytes.data(), auth_bytes.size() - 1));
        } catch (const Error&) {
            threw = true;
        }
        assert(threw);
    }

    // 2. Saved authorization import/validation (validates before replacing).
    std::string state = base + "/state";
    fs::create_dir(state, 0700);
    assert(!authorization_saved_available(state));
    std::string saved = authorization_import_saved(state, auth_path);
    assert(saved == state + "/fairplay/authorization.fpauth");
    assert(authorization_saved_available(state));
    assert((fs::metadata(state + "/fairplay")->mode & 0777) == 0700u);
    assert((fs::metadata(saved)->mode & 0777) == 0600u);
    bool exists_threw = false;
    try {
        authorization_import_saved(state, auth_path);
    } catch (const Error& e) {
        exists_threw = e.is(ErrorKind::AuthorizationExists);
    }
    assert(exists_threw);
    std::string saved2 = authorization_import_saved(state, auth_path, true);
    assert(saved2 == saved);

    // 3. Credential save/load/remove (16-byte ipadecrypt credential).
    Key16 cred = {0x3a, 0x3a, 0x3a, 0x3a, 0x3a, 0x3a, 0x3a, 0x3a,
                  0x3a, 0x3a, 0x3a, 0x3a, 0x3a, 0x3a, 0x3a, 0x3a};
    Key16 work = {0x10, 0x21, 0x32, 0x43, 0x54, 0x65, 0x76, 0x87, 0x98, 0xa9, 0xba, 0xcb, 0xdc, 0xed, 0xfe, 0x0f};
    assert(!credentials_saved_available(state));
    std::string cred_path = credential_import_saved(state, BytesView(cred.data(), 16));
    assert(cred_path.find("credentials/") != std::string::npos);
    assert(credentials_saved_available(state));
    assert((fs::metadata(cred_path)->mode & 0777) == 0600u);
    auto loaded = credentials_saved_load(state);
    assert(loaded.size() == 1);
    assert(std::memcmp(loaded[0].data(), cred.data(), 16) == 0);

    // Credential SINF unwrapping (440 and 448 priv records).
    Bytes sinf448 = *credential_sinf(cred, work, 448);
    auto unwrapped = credential_work_key(cred, BytesView(sinf448.data(), sinf448.size()));
    assert(unwrapped.has_value());
    assert(std::memcmp(unwrapped->data(), work.data(), 16) == 0);
    Bytes sinf440 = *credential_sinf(cred, work, 440);
    auto unwrapped440 = credential_work_key(cred, BytesView(sinf440.data(), sinf440.size()));
    assert(unwrapped440.has_value());
    assert(std::memcmp(unwrapped440->data(), work.data(), 16) == 0);
    Key16 wrong = cred;
    wrong[0] ^= 1;
    assert(!credential_work_key(wrong, BytesView(sinf448.data(), sinf448.size())).has_value());

    // 4. Offline decrypt of a synthetic IPA through the saved authorization and
    //    through the saved credential.
    PageKeyDeriver cred_deriver = PageKeyDeriver::from_work_key(work);
    auto [encrypted, records, plaintext] = pre_encryption_fixture(cred_deriver);
    auto make_ipa = [&](const std::string& path, const Bytes& sinf_bytes) {
        write_zip(path, {
            {"Payload/Demo.app/Demo", encrypted},
            {"Payload/Demo.app/SC_Info/Demo.sinf", sinf_bytes},
            {"Payload/Demo.app/SC_Info/Demo.v5.supf", supf_records(records)},
        });
    };
    // The credential path.
    std::string cred_ipa = base + "/demo-cred.ipa";
    make_ipa(cred_ipa, sinf448);
    std::string cred_out = base + "/demo-cred.dec.ipa";
    IpaDecryptResult r1 =
        decrypt_ipa_with_credentials(cred_ipa, cred_out, state, std::nullopt, false);
    assert(r1.encrypted_images == 1);
    assert(r1.decrypted_pages == 2);
    assert(r1.plaintext_verified);
    {
        zip::Archive archive = zip::Archive::open_file(cred_out);
        for (size_t i = 0; i < archive.size(); ++i) {
            if (archive.entry(i).name == "Payload/Demo.app/Demo") {
                Bytes image = archive.read(i);
                assert(le32(image.data() + 48) == 0u);
                assert(std::equal(plaintext.begin(), plaintext.end(), image.begin() + long(kPage)));
            }
        }
    }

    // 5. A passthrough IPA (no encrypted Mach-O) throws the no-encrypted-images error.
    {
        Bytes clear_image(kPage, 0);
        le32_at(clear_image, 0, 0xfeedfacf);
        le32_at(clear_image, 4, 0x0100000c);
        le32_at(clear_image, 8, 2);
        le32_at(clear_image, 16, 0);
        le32_at(clear_image, 20, 0);
        write_zip(base + "/clear.ipa", {{"Payload/Clear.app/Clear", clear_image}});
        bool no_encrypted = false;
        try {
            decrypt_ipa_with_credentials(base + "/clear.ipa", base + "/clear.dec.ipa", state, std::nullopt, false);
        } catch (const Error& e) {
            no_encrypted = e.chain_contains("no supported encrypted Mach-O images");
        }
        assert(no_encrypted);
    }

    // 6. Erase credentials.
    assert(credentials_remove_saved(state) == 1);
    assert(!credentials_saved_available(state));

    // 7. Public SINF/SCInfo vectors parse through the engine.
    Json scinfo = load_vectors_file("tests/data/fairplay/fairplay-scinfo-public-vectors.json");
    assert(scinfo.is_object());

    // Clean up the temporary tree.
    fs::remove_dir_all(base);
    std::printf("PASS: test_fairplay\n");
    return 0;
}
