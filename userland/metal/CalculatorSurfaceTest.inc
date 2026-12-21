// SPDX-License-Identifier: MIT

// Calculator can discover a Metal device without drawing into an IOSurface.
// Submit a blit in the opt-in Calculator trial and verify its pixels from the CPU.
static const char *calculatorSurfaceTest(id<MTLDevice> device, IOSurfaceRef surface) {
    constexpr NSUInteger width = 64;
    constexpr NSUInteger height = 64;
    constexpr NSUInteger row = width * 4;
    constexpr NSUInteger bytes = row * height;
    constexpr uint32_t pixel = 0xffb73e19;

    const size_t surfaceRow = IOSurfaceGetBytesPerRow(surface);
    if (surfaceRow != row || IOSurfaceGetAllocSize(surface) < bytes) return "unexpected surface layout";
    if (IOSurfaceLock(surface, 0, nullptr) != 0) return "initial lock failed";
    void *base = IOSurfaceGetBaseAddress(surface);
    if (base) memset(base, 0, bytes);
    if (IOSurfaceUnlock(surface, 0, nullptr) != 0) return "initial unlock failed";
    if (!base) return "surface has no CPU mapping";

    auto descriptor = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                                                                          width:width height:height mipmapped:NO];
    descriptor.storageMode = MTLStorageModeShared;
    descriptor.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    id<MTLTexture> texture = [device newTextureWithDescriptor:descriptor iosurface:surface plane:0];
    if (!texture) return "texture import failed";

    id<MTLBuffer> source = [device newBufferWithLength:bytes options:MTLResourceStorageModeShared];
    if (!source || !source.contents) return "source buffer allocation failed";
    auto *pixels = static_cast<uint32_t *>(source.contents);
    for (NSUInteger i = 0; i < width * height; ++i) pixels[i] = pixel;

    id<MTLCommandQueue> queue = [device newCommandQueue];
    id<MTLCommandBuffer> command = [queue commandBuffer];
    id<MTLBlitCommandEncoder> blit = [command blitCommandEncoder];
    if (!blit) return "blit encoder creation failed";
    [blit copyFromBuffer:source sourceOffset:0 sourceBytesPerRow:row sourceBytesPerImage:bytes
              sourceSize:MTLSizeMake(width, height, 1) toTexture:texture destinationSlice:0
        destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)];
    [blit endEncoding];
    [command commit];
    [command waitUntilCompleted];
    if (command.status != MTLCommandBufferStatusCompleted) return "blit command failed";

    if (IOSurfaceLock(surface, kIOSurfaceLockReadOnly, nullptr) != 0) return "readback lock failed";
    const auto *actual = static_cast<const uint32_t *>(IOSurfaceGetBaseAddress(surface));
    const size_t stride = surfaceRow / sizeof(uint32_t);
    bool matches = actual != nullptr;
    for (NSUInteger y = 0; y < height && matches; ++y) {
        for (NSUInteger x = 0; x < width; ++x) {
            if (actual[y * stride + x] != pixel) { matches = false; break; }
        }
    }
    if (IOSurfaceUnlock(surface, kIOSurfaceLockReadOnly, nullptr) != 0) return "readback unlock failed";
    return matches ? "GPU blit and CPU readback passed" : "GPU readback mismatch";
}

static void testCalculatorSurface(id<MTLDevice> device, unsigned port) {
    if (strcmp(getprogname(), "Calculator") != 0) return;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        @autoreleasepool {
            IOSurfaceRef surface = IOSurfaceCreate((__bridge CFDictionaryRef)@{
                (__bridge NSString *)kIOSurfaceWidth: @64,
                (__bridge NSString *)kIOSurfaceHeight: @64,
                (__bridge NSString *)kIOSurfaceBytesPerElement: @4,
                (__bridge NSString *)kIOSurfaceBytesPerRow: @256,
                (__bridge NSString *)kIOSurfacePixelFormat: @0x42475241,
            });
            const char *result = "surface allocation failed";
            @try {
                if (surface) result = calculatorSurfaceTest(device, surface);
            } @catch (NSException *exception) {
                result = "Metal exception";
            } @finally {
                if (surface) CFRelease(surface);
            }
            fprintf(stderr, "Calculator NativeAdreno IOSurface test: %s\n", result);
            if (Gpu *reporter = makeGpu(port)) {
                reporter->mark(strcmp(result, "GPU blit and CPU readback passed") == 0 ? 0x68d0 : 0x68df);
                delete reporter;
            }
        }
    });
}
