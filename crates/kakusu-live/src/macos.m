// Framework boundary. All blocking calls run on a worker. Async callbacks own
// Objective-C objects only and never borrow a Rust pointer across a return.
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <Metal/Metal.h>
#import <CoreVideo/CoreVideo.h>
#import <unistd.h>

static SCShareableContent *content(void) {
    if (!CGPreflightScreenCaptureAccess()) return nil;
    dispatch_semaphore_t ready = dispatch_semaphore_create(0);
    __block SCShareableContent *result = nil;
    [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:NO
        completionHandler:^(SCShareableContent *c, NSError *error) {
            if (!error) result = c;
            dispatch_semaphore_signal(ready);
        }];
    if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 5*NSEC_PER_SEC))) return nil;
    return result;
}

int kk_permission(int request) {
    if (@available(macOS 12.3, *)) {
        return CGPreflightScreenCaptureAccess() || (request && CGRequestScreenCaptureAccess());
    }
    return 0;
}

static BOOL eligible(SCRunningApplication *app) {
    NSString *bid = app.bundleIdentifier;
    return app.processID != getpid() && bid.length && ![bid containsString:@"\n"] &&
        ![bid isEqual:@"dev.kakusu.app"] &&
        ![bid isEqual:NSBundle.mainBundle.bundleIdentifier] &&
        ![bid.lowercaseString containsString:@"notificationcenter"];
}

int kk_sources(void *ctx, void (*add)(void *, uint32_t, const char *, const char *)) {
    @autoreleasepool {
        SCShareableContent *list = content();
        for (SCDisplay *d in list.displays) {
            NSString *name = [NSString stringWithFormat:@"Display %u  ·  %ld × %ld", d.displayID,
                              (long)d.width, (long)d.height];
            add(ctx, d.displayID, name.UTF8String, "");
        }
        for (SCRunningApplication *a in list.applications) {
            if (eligible(a) && a.applicationName.length)
                add(ctx, 0, a.applicationName.UTF8String, a.bundleIdentifier.UTF8String);
        }
        return list.displays.count > 0;
    }
}

int kk_running(const char *bundle) {
    @autoreleasepool {
        return [NSRunningApplication runningApplicationsWithBundleIdentifier:
                [NSString stringWithUTF8String:bundle]].count > 0;
    }
}

@interface KKStream : NSObject <SCStreamOutput, SCStreamDelegate> {
@public
    CVPixelBufferRef latest;
    uint64_t received, skipped;
    BOOL failed;
    dispatch_semaphore_t available;
    double heartbeat, captured;
    CGDirectDisplayID source;
    CGRect originalBounds;
    BOOL mainOnly;
}
@property(nonatomic,strong) SCStream *stream;
@end

@implementation KKStream
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    @synchronized(self) { failed = YES; dispatch_semaphore_signal(available); }
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample
        ofType:(SCStreamOutputType)type {
    @autoreleasepool {
        if (type != SCStreamOutputTypeScreen) return;
        NSArray *data = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, NO);
        NSNumber *status = data.firstObject[SCStreamFrameInfoStatus];

        CVPixelBufferRef frame = CMSampleBufferGetImageBuffer(sample);
        @synchronized(self) {
            heartbeat = NSProcessInfo.processInfo.systemUptime;
            if (status && status.integerValue == SCFrameStatusIdle) return;
            if (!status || !CMSampleBufferIsValid(sample) ||
                (status.integerValue != SCFrameStatusComplete && status.integerValue != SCFrameStatusStarted)
                || !frame || CVPixelBufferGetPixelFormatType(frame) != kCVPixelFormatType_32BGRA
                || !CVPixelBufferGetIOSurface(frame)) {
                failed = YES;
                return;
            }
            received++;
            if (latest) { skipped++; CVPixelBufferRelease(latest); }
            else dispatch_semaphore_signal(available);
            captured = heartbeat;
            latest = CVPixelBufferRetain(frame);
        }
    }
}
- (void)dealloc { if (latest) CVPixelBufferRelease(latest); }
@end

// An inclusion snapshot keeps newly launched or unknown apps out of the stream.
// Refreshing the snapshot requires a full session restart and a fresh timeline.
void *kk_start(uint32_t display, const char *only, const char *excluded, uint32_t *width, uint32_t *height) {
    @autoreleasepool {
        SCShareableContent *list = content();
        SCDisplay *target = nil;
        for (SCDisplay *d in list.displays)
            if (d.displayID == (display ?: CGMainDisplayID())) target = d;
        if (!target || target.width <= 0 || target.height <= 0) return NULL;
        NSString *bundle = [NSString stringWithUTF8String:only];
        NSArray *blocked = [[NSString stringWithUTF8String:excluded] componentsSeparatedByString:@"\n"];
        NSMutableArray *allowed = [NSMutableArray array];
        for (SCRunningApplication *a in list.applications) {
            if (eligible(a) && ![blocked containsObject:a.bundleIdentifier] &&
                (!bundle.length || [bundle isEqual:a.bundleIdentifier])) [allowed addObject:a];
        }
        if (!allowed.count) return NULL;
        SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:target
            includingApplications:allowed exceptingWindows:@[]];
        SCStreamConfiguration *cfg = [SCStreamConfiguration new];
        double scale = MIN(1920.0/target.width, 1080.0/target.height);
        *width = MAX(2, (int)(target.width * scale / 2) * 2);
        *height = MAX(2, (int)(target.height * scale / 2) * 2);
        // Stable canvas for OBS. Never stretch the display to match the output.
        cfg.width = 1920;
        cfg.height = 1080;
        cfg.destinationRect = CGRectMake((1920-*width)/2, (1080-*height)/2, *width, *height);
        cfg.minimumFrameInterval = CMTimeMake(1,30);
        cfg.pixelFormat = kCVPixelFormatType_32BGRA;
        cfg.queueDepth = 5;
        cfg.showsCursor = NO;
        cfg.backgroundColor = CGColorGetConstantColor(kCGColorBlack);
        KKStream *owner = [KKStream new];
        owner->available = dispatch_semaphore_create(0);
    owner->heartbeat = NSProcessInfo.processInfo.systemUptime;
    owner->source = target.displayID;
        owner->mainOnly = display == 0;
        owner->originalBounds = CGDisplayBounds(target.displayID);
        SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:owner];
        owner.stream = stream;
        dispatch_queue_t queue = dispatch_queue_create("kakusu.live.capture", DISPATCH_QUEUE_SERIAL);
        if (![stream addStreamOutput:owner type:SCStreamOutputTypeScreen sampleHandlerQueue:queue error:NULL]) {
            owner.stream = nil;
            return NULL;
        }
        [stream startCaptureWithCompletionHandler:^(NSError *error) {
            if (error) @synchronized(owner) { owner->failed = YES; }
        }];
        return (__bridge_retained void *)owner;
    }
}

uint32_t kk_display(void *ptr) {
    KKStream *owner = (__bridge KKStream *)ptr;
    return owner->source;
}

// Idle callbacks count as healthy even when there are no new pixels.
int kk_healthy(void *ptr, double *bounds) {
    @autoreleasepool {
        KKStream *owner = (__bridge KKStream *)ptr;
        @synchronized(owner) {
            CGRect r = owner->originalBounds;
            if (owner->failed || !CGDisplayIsActive(owner->source) ||
                (owner->mainOnly && owner->source != CGMainDisplayID()) ||
                !CGRectEqualToRect(r,CGDisplayBounds(owner->source)) ||
                NSProcessInfo.processInfo.systemUptime - owner->heartbeat > 5) return 0;
            bounds[0]=r.origin.x; bounds[1]=r.origin.y;
            bounds[2]=r.size.width; bounds[3]=r.size.height;
            return 1;
        }
    }
}

int kk_take(void *ptr, CVPixelBufferRef *out, uint64_t *received, uint64_t *skipped, uint64_t *age) {
    @autoreleasepool {
        KKStream *owner = (__bridge KKStream *)ptr;
        dispatch_semaphore_wait(owner->available, dispatch_time(DISPATCH_TIME_NOW, 100*NSEC_PER_MSEC));
        @synchronized(owner) {
            if (owner->failed) return 0;
            *received = owner->received;
            *skipped = owner->skipped;
            *out = owner->latest;
            if (*out) *age = (uint64_t)((NSProcessInfo.processInfo.systemUptime - owner->captured)*1000);
            owner->latest = NULL;
            return 1;
        }
    }
}

void kk_stop(void *ptr) {
    @autoreleasepool {
        KKStream *owner = (__bridge_transfer KKStream *)ptr;
        SCStream *stream = owner.stream;
        owner.stream = nil;
        [stream removeStreamOutput:owner type:SCStreamOutputTypeScreen error:NULL];
        [stream stopCaptureWithCompletionHandler:nil];
    }
}

int kk_read(CVPixelBufferRef frame, uint32_t w, uint32_t h, uint8_t *out) {
    if (CVPixelBufferGetWidth(frame) != w || CVPixelBufferGetHeight(frame) != h ||
        CVPixelBufferLockBaseAddress(frame, kCVPixelBufferLock_ReadOnly)) return 0;
    const uint8_t *base = CVPixelBufferGetBaseAddress(frame);
    size_t stride = CVPixelBufferGetBytesPerRow(frame);
    BOOL ok = base && stride >= 4*w;
    if (ok) for (size_t y=0; y<h; y++) {
        const uint8_t *row = base + stride*y;
        for (size_t x=0; x<w; x++) {
            *out++ = row[4*x+2];
            *out++ = row[4*x+1];
            *out++ = row[4*x];
        }
    }
    return !CVPixelBufferUnlockBaseAddress(frame, kCVPixelBufferLock_ReadOnly) && ok;
}

@interface KKMetal : NSObject {
@public
    id<MTLDevice> device;
    id<MTLCommandQueue> queue;
    id<MTLComputePipelineState> pipeline;
    CVMetalTextureCacheRef cache;
    CVPixelBufferPoolRef pool;
    id<MTLBuffer> cover;
    size_t width, height;
}
@end
@implementation KKMetal
- (void)dealloc {
    if (cache) CFRelease(cache);
    if (pool) CFRelease(pool);
}
@end

void *kk_gpu(const char *source, uint32_t w, uint32_t h) {
    @autoreleasepool {
        KKMetal *gpu = [KKMetal new];
        gpu->width = w;
        gpu->height = h;
        id<MTLDevice> device = gpu->device = MTLCreateSystemDefaultDevice();
        gpu->queue = [device newCommandQueue];
        id<MTLLibrary> library = [device newLibraryWithSource:[NSString stringWithUTF8String:source]
                                                     options:nil error:NULL];
        id<MTLFunction> kernel = [library newFunctionWithName:@"protect"];
        if (!kernel) return NULL;
        gpu->pipeline = [device newComputePipelineStateWithFunction:kernel error:NULL];
        gpu->cover = [device newBufferWithLength:w*h/4 options:MTLResourceStorageModeShared];
        NSDictionary *attrs = @{
            (id)kCVPixelBufferWidthKey:@(w), (id)kCVPixelBufferHeightKey:@(h),
            (id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange),
            (id)kCVPixelBufferMetalCompatibilityKey:@YES, (id)kCVPixelBufferIOSurfacePropertiesKey:@{}
        };
        if (!gpu->pipeline || !gpu->queue || !gpu->cover ||
            CVMetalTextureCacheCreate(NULL,NULL,device,NULL,&gpu->cache) ||
            CVPixelBufferPoolCreate(NULL,NULL,(__bridge CFDictionaryRef)attrs,&gpu->pool))
            return NULL;
        return (__bridge_retained void *)gpu;
    }
}

void kk_gpu_release(void *ptr) {
    @autoreleasepool { (void)CFBridgingRelease(ptr); }
}

CVPixelBufferRef kk_render(void *ptr, CVPixelBufferRef input, const uint8_t *mask) {
    @autoreleasepool {
        KKMetal *gpu = (__bridge KKMetal *)ptr;
        size_t w = gpu->width, h = gpu->height;
        if (CVPixelBufferGetWidth(input) != w || CVPixelBufferGetHeight(input) != h) return NULL;
        memcpy(gpu->cover.contents, mask, w*h/4);
        CVPixelBufferRef dst = NULL;
        NSDictionary *limit = @{(id)kCVPixelBufferPoolAllocationThresholdKey:@8};
        if (CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(NULL, gpu->pool,
                (__bridge CFDictionaryRef)limit, &dst)) return NULL;
        CVMetalTextureRef textures[3] = {};
        BOOL ok = !CVMetalTextureCacheCreateTextureFromImage(NULL, gpu->cache, input, NULL,
                    MTLPixelFormatBGRA8Unorm, w,h,0,&textures[0]) &&
                  !CVMetalTextureCacheCreateTextureFromImage(NULL, gpu->cache, dst, NULL,
                    MTLPixelFormatR8Unorm, w,h,0,&textures[1]) &&
                  !CVMetalTextureCacheCreateTextureFromImage(NULL, gpu->cache, dst, NULL,
                    MTLPixelFormatRG8Unorm, w/2,h/2,1,&textures[2]);
        for (int i = 0; ok && i < 3; i++)
            ok = textures[i] && CVMetalTextureGetTexture(textures[i]);
        if (ok) {
            id<MTLCommandBuffer> command = [gpu->queue commandBuffer];
            id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
            [encoder setComputePipelineState:gpu->pipeline];
            [encoder setBuffer:gpu->cover offset:0 atIndex:0];
            for (int i = 0; i < 3; i++)
                [encoder setTexture:CVMetalTextureGetTexture(textures[i]) atIndex:i];
            [encoder dispatchThreadgroups:MTLSizeMake((w/2+15)/16, (h/2+15)/16, 1)
                   threadsPerThreadgroup:MTLSizeMake(16,16,1)];
            [encoder endEncoding];
            dispatch_semaphore_t done = dispatch_semaphore_create(0);
            // On timeout the owner terminates. Keep the surfaces and texture
            // wrappers alive until the GPU really releases this command.
            NSArray *resources = @[(__bridge id)input, (__bridge id)dst, (__bridge id)textures[0],
                                   (__bridge id)textures[1], (__bridge id)textures[2], gpu];
            [command addCompletedHandler:^(id<MTLCommandBuffer> finished) {
                (void)finished; (void)resources.count;
                dispatch_semaphore_signal(done);
            }];
            [command commit];
            ok = encoder && !dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 2*NSEC_PER_SEC))
                         && command.status == MTLCommandBufferStatusCompleted;
        }
        for (int i=0;i<3;i++) if (textures[i]) CFRelease(textures[i]);
        if (!ok) { CFRelease(dst); return NULL; }
        return dst;
    }
}

// Advisory, click-through display overlay. Never part of the protected stream.
@interface KKMasks : NSView
@property(nonatomic,copy) NSArray<NSValue *> *boxes;
@end
@implementation KKMasks
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    [[NSColor clearColor] setFill];
    NSRectFillUsingOperation(dirty, NSCompositingOperationCopy);
    [[NSColor blackColor] setFill];
    for (NSValue *box in self.boxes) NSRectFill(NSIntegralRect(box.rectValue));
}
@end

void kk_overlay(uint32_t display, uint32_t w, uint32_t h, const uint32_t *rects, size_t count) {
    if (!NSThread.isMainThread) return;
    static NSPanel *panel;
    NSScreen *screen = nil;
    if (count) for (NSScreen *candidate in NSScreen.screens)
        if ([candidate.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == (display ?: CGMainDisplayID()))
            screen = candidate;
    if (!screen || !w || !h) {
        [panel orderOut:nil];
        panel = nil;
        return;
    }
    if (!panel) {
        panel = [[NSPanel alloc] initWithContentRect:screen.frame
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        panel.releasedWhenClosed = NO;
        panel.opaque = NO;
        panel.hasShadow = NO;
        panel.backgroundColor = NSColor.clearColor;
        panel.ignoresMouseEvents = YES;
        panel.hidesOnDeactivate = NO;
        panel.level = NSStatusWindowLevel;
        panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                   NSWindowCollectionBehaviorFullScreenAuxiliary;
        panel.contentView = [KKMasks new];
    }
    [panel setFrame:screen.frame display:NO];
    CGFloat sx = screen.frame.size.width/w, sy = screen.frame.size.height/h;
    NSMutableArray *boxes = [NSMutableArray array];
    for (size_t i=0; i<count; i++,rects+=4)
        [boxes addObject:[NSValue valueWithRect:NSMakeRect(rects[0]*sx,rects[1]*sy,rects[2]*sx,rects[3]*sy)]];
    KKMasks *view = (KKMasks *)panel.contentView;
    view.boxes = boxes;
    view.needsDisplay = YES;
    if (!panel.visible) [panel orderFrontRegardless];
}
