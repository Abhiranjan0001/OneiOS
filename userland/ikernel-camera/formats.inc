// SPDX-License-Identifier: GPL-3.0-or-later
// Fig's named stream modes are sourced only from the loaded camera profile.
// StillImage always remains at the sensor dimensions; PrimaryScaler follows the
// selected profile mode. Included by build_ikernel_guest.rs after StreamState.
static NSArray *oneios_supported_formats(NSDictionary *formats, NSDictionary *deviceFormats, NSDictionary *presets,
                                         int stillWidth, int stillHeight, NSSet **outVideoNames,
                                         int *outFallbackWidth, int *outFallbackHeight, int *outFallbackFps) {
  if (outVideoNames) *outVideoNames = nil;
  __block int fallbackWidth = stillWidth > 1920 ? 1920 : stillWidth;
  __block int fallbackHeight = stillHeight > 1080 ? 1080 : stillHeight;
  __block int fallbackFps = 0;
  if (outFallbackWidth) *outFallbackWidth = fallbackWidth;
  if (outFallbackHeight) *outFallbackHeight = fallbackHeight;
  if (outFallbackFps) *outFallbackFps = 0;
  if (![formats isKindOfClass:[NSDictionary class]] || formats.count == 0) return @[];
  __block NSString *photoStreamName = nil;
  __block NSString *photoDeviceFormatName = nil;
  if ([presets isKindOfClass:[NSDictionary class]] && [deviceFormats isKindOfClass:[NSDictionary class]]) {
    [presets enumerateKeysAndObjectsUsingBlock:^(id preset, id value, BOOL *stop) {
      (void)stop;
      if (![preset isKindOfClass:[NSString class]] || ![value isKindOfClass:[NSDictionary class]] ||
          [(NSString *)preset rangeOfString:@"Photo" options:NSCaseInsensitiveSearch].location == NSNotFound) return;
      id deviceFormatName = value[@"DeviceFormat"];
      NSDictionary *deviceFormat = [deviceFormatName isKindOfClass:[NSString class]] ? deviceFormats[deviceFormatName] : nil;
      id streamName = [deviceFormat isKindOfClass:[NSDictionary class]] ? deviceFormat[@"CaptureStreamFormat"] : nil;
      if ([deviceFormatName isKindOfClass:[NSString class]] &&
          [streamName isKindOfClass:[NSString class]] && [formats[streamName] isKindOfClass:[NSDictionary class]]) {
        photoStreamName = streamName;
        photoDeviceFormatName = deviceFormatName;
      }
    }];
  }
  if (photoStreamName && [presets isKindOfClass:[NSDictionary class]] &&
      [deviceFormats isKindOfClass:[NSDictionary class]]) {
    __block long long bestArea = -1;
    [presets enumerateKeysAndObjectsUsingBlock:^(id preset, id value, BOOL *stop) {
      (void)stop;
      if (![preset isKindOfClass:[NSString class]] || ![value isKindOfClass:[NSDictionary class]] ||
          [(NSString *)preset rangeOfString:@"Photo" options:NSCaseInsensitiveSearch].location != NSNotFound) return;
      id deviceFormatName = value[@"DeviceFormat"];
      NSDictionary *deviceFormat = [deviceFormatName isKindOfClass:[NSString class]] ? deviceFormats[deviceFormatName] : nil;
      id streamName = [deviceFormat isKindOfClass:[NSDictionary class]] ? deviceFormat[@"CaptureStreamFormat"] : nil;
      if (![deviceFormatName isKindOfClass:[NSString class]] ||
          ![streamName isKindOfClass:[NSString class]] || ![streamName isEqualToString:photoStreamName] ||
          [deviceFormatName isEqualToString:photoDeviceFormatName]) return;
      int width = [deviceFormat[@"Width"] intValue], height = [deviceFormat[@"Height"] intValue];
      if (width <= 0 || height <= 0 || width > 4096 || height > 3072) return;
      id rate = value[@"MaxFrameRate"] ?: deviceFormat[@"MaxFrameRateOverride"];
      int fps = [rate isKindOfClass:[NSNumber class]] ? [rate intValue] : 0;
      long long area = (long long)width * height;
      if (area > bestArea || (area == bestArea && fps > fallbackFps)) {
        bestArea = area;
        fallbackWidth = width;
        fallbackHeight = height;
        fallbackFps = fps;
      }
    }];
  }
  if (outFallbackWidth) *outFallbackWidth = fallbackWidth;
  if (outFallbackHeight) *outFallbackHeight = fallbackHeight;
  if (outFallbackFps) *outFallbackFps = fallbackFps;
  NSMutableSet *videoNames = [NSMutableSet set];
  // Older profiles point every device format at one sensor-sized Fig entry.
  // Without an explicit Photo mapping, do not reinterpret that entry as video.
  if (photoStreamName && [deviceFormats isKindOfClass:[NSDictionary class]]) {
    [deviceFormats enumerateKeysAndObjectsUsingBlock:^(id deviceFormatName, id value, BOOL *stop) {
      (void)stop;
      if (![value isKindOfClass:[NSDictionary class]]) return;
      id streamName = value[@"CaptureStreamFormat"];
      if (![streamName isKindOfClass:[NSString class]] ||
          ![formats[streamName] isKindOfClass:[NSDictionary class]] ||
          [streamName isEqualToString:photoStreamName]) return;
      [videoNames addObject:streamName];
    }];
  }
  NSArray *names = [[formats allKeys] sortedArrayUsingSelector:@selector(compare:)];
  NSMutableArray *result = [NSMutableArray arrayWithCapacity:names.count];
  NSDictionary *stillOutput = @{
    @"NativeWidth" : @(stillWidth), @"NativeHeight" : @(stillHeight),
    @"SupportedPixelFormats" : @[ @0x34323076, @0x34323066 ]
  };
  for (id name in names) {
    id value = formats[name];
    if (![name isKindOfClass:[NSString class]] || ![value isKindOfClass:[NSDictionary class]]) continue;
    NSDictionary *entry = value;
    id widthValue = entry[@"SensorWidth"], heightValue = entry[@"SensorHeight"];
    if (![widthValue isKindOfClass:[NSNumber class]] || ![heightValue isKindOfClass:[NSNumber class]]) continue;
    int width = [widthValue intValue], height = [heightValue intValue];
    if (width <= 0 || height <= 0 || width > 4096 || height > 3072) continue;
    NSMutableDictionary *format = [NSMutableDictionary dictionaryWithCapacity:8];
    format[@"FormatName"] = name;
    format[@"SensorWidth"] = @(width);
    format[@"SensorHeight"] = @(height);
    CMVideoFormatDescriptionRef description = NULL;
    if (CMVideoFormatDescriptionCreate(NULL, 0x34323066u, width, height, NULL, &description) == noErr &&
        description != NULL) {
      format[@"FormatDescription"] = (id)description;
      CFRelease(description);
    }
    format[@"VideoMinFrameRate"] = @2.0;
    format[@"VideoMaxIntegrationTime"] = @(1000000 / 15);
    id maxRate = entry[@"MaxFrameRate"];
    if ([maxRate isKindOfClass:[NSNumber class]] && [maxRate intValue] > 0) {
      format[@"VideoMaxFrameRate"] = maxRate;
    }
    BOOL videoMode = [videoNames containsObject:name];
    int previewWidth = videoMode ? width : fallbackWidth;
    int previewHeight = videoMode ? height : fallbackHeight;
    NSDictionary *videoOutput = @{
      @"NativeWidth" : @(previewWidth), @"NativeHeight" : @(previewHeight),
      @"SupportedPixelFormats" : @[ @0x34323076, @0x34323066 ]
    };
    NSDictionary *rawOutput = @{
      @"NativeWidth" : @(width), @"NativeHeight" : @(height),
      @"SupportedPixelFormats" : @[ @0x62766338, @0x62786338, @0x62676734, @0x72676734,
                                     @0x67627234, @0x67726234, @0x62677032, @0x62703136,
                                     @0x34323066, @0x34323076 ]
    };
    NSDictionary *hueOutput = @{
      @"NativeWidth" : @(previewWidth), @"NativeHeight" : @(previewHeight),
      @"SupportedPixelFormats" : @[ @0x4c303038, @0x34323066, @0x34323076, @0x42475241 ]
    };
    format[@"SupportedOutputs"] = @{
      @"PrimaryScaler" : videoOutput,
      @"IntermediateTap" : videoOutput,
      @"SecondaryScaler" : videoOutput,
      @"Depth" : videoOutput,
      @"StillImage" : stillOutput,
      @"StillImageRaw" : rawOutput,
      @"Raw" : rawOutput,
      @"StillImageQuadra" : rawOutput,
      @"StillImageIntermediateTap" : stillOutput,
      @"HueMap" : hueOutput,
      @"FrontEndPyramidScale0" : videoOutput,
      @"FrontEndPyramidScale1" : videoOutput,
      @"SecureSurfaces" : videoOutput
    };
    format[@"SensorRawPixelFormat"] = @0x62766338;
    [result addObject:format];
  }
  if (outVideoNames) *outVideoNames = [videoNames copy];
  return [[result copy] autorelease];
}

static int oneios_default_format_index(NSArray *formats, NSSet *videoNames) {
  for (NSUInteger index = 0; index < formats.count; index++) {
    id value = formats[index];
    id name = [value isKindOfClass:[NSDictionary class]] ? value[@"FormatName"] : nil;
    if ([name isKindOfClass:[NSString class]] && [videoNames containsObject:name]) return (int)index;
  }
  return formats.count > 0 ? 0 : -1;
}

// A stream's output pools belong to the graph configuration that created them.
// Only permit a different mode between pump sessions; the next Start then opens
// transport with the selected dimensions/rate and the graph's newly supplied pools.
static BOOL oneios_format_change_allowed_locked(const struct StreamState *state, int index) {
  return (!state->pumping && state->control == 0) || index == state->formatIndex;
}

static BOOL oneios_select_format_locked(struct StreamState *state, int index) {
  if (index < 0 || (NSUInteger)index >= state->supportedFormats.count) return NO;
  NSDictionary *format = state->supportedFormats[(NSUInteger)index];
  NSNumber *width = format[@"SensorWidth"], *height = format[@"SensorHeight"];
  if (![width isKindOfClass:[NSNumber class]] || ![height isKindOfClass:[NSNumber class]]) return NO;
  state->formatIndex = index;
  BOOL videoMode = [state->videoFormatNames containsObject:format[@"FormatName"]];
  BOOL preserveLegacyConfiguration = !videoMode && state->videoFormatNames.count == 0 &&
      state->fallbackVideoFPS > 0;
  state->videoWidth = videoMode ? [width intValue] : state->fallbackVideoWidth;
  state->videoHeight = videoMode ? [height intValue] : state->fallbackVideoHeight;
  NSNumber *rate = videoMode && [format[@"VideoMaxFrameRate"] isKindOfClass:[NSNumber class]]
      ? format[@"VideoMaxFrameRate"] : nil;
  state->videoFPS = rate ? [rate intValue] : state->fallbackVideoFPS;
  state->properties[@"FormatIndex"] = @(index);
  if (videoMode && state->videoFPS > 0) {
    state->properties[@"MinimumFrameRate"] = @(state->videoFPS);
    state->properties[@"MaximumFrameRate"] = @(state->videoFPS);
  } else if (state->videoFPS > 0) {
    if (!state->properties[@"MaximumFrameRate"]) state->properties[@"MaximumFrameRate"] = @(state->videoFPS);
  } else if (state->videoFormatNames.count > 0) {
    [state->properties removeObjectForKey:@"MinimumFrameRate"];
    [state->properties removeObjectForKey:@"MaximumFrameRate"];
  }
  NSMutableDictionary *outputs = [state->properties[@"VideoOutputConfigurations"] isKindOfClass:[NSDictionary class]]
      ? [[state->properties[@"VideoOutputConfigurations"] mutableCopy] autorelease] : [NSMutableDictionary dictionary];
  for (NSString *key in @[@"PrimaryScaler", @"SecondaryScaler", @"IntermediateTap", @"Depth",
                          @"StillImageRaw", @"Raw", @"StillImageQuadra", @"StillImageIntermediateTap",
                          @"HueMap", @"FrontEndPyramidScale0", @"FrontEndPyramidScale1", @"SecureSurfaces"]) {
    NSMutableDictionary *config = [outputs[key] isKindOfClass:[NSDictionary class]]
        ? [[outputs[key] mutableCopy] autorelease] : [NSMutableDictionary dictionary];
    if (videoMode || !preserveLegacyConfiguration || ![config[@"Width"] isKindOfClass:[NSNumber class]])
      config[@"Width"] = @(state->videoWidth);
    if (videoMode || !preserveLegacyConfiguration || ![config[@"Height"] isKindOfClass:[NSNumber class]])
      config[@"Height"] = @(state->videoHeight);
    if (![config[@"PixelFormat"] isKindOfClass:[NSNumber class]]) config[@"PixelFormat"] = @0x34323066;
    outputs[key] = config;
  }
  NSMutableDictionary *still = [outputs[@"StillImage"] isKindOfClass:[NSDictionary class]]
      ? [[outputs[@"StillImage"] mutableCopy] autorelease] : [NSMutableDictionary dictionary];
  still[@"Width"] = @(state->width);
  still[@"Height"] = @(state->height);
  if (![still[@"PixelFormat"] isKindOfClass:[NSNumber class]]) still[@"PixelFormat"] = @0x34323066;
  outputs[@"StillImage"] = still;
  state->properties[@"VideoOutputConfigurations"] = outputs;
  return YES;
}

