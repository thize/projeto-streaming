#include <algorithm>
#include <jni.h>
#include <oboe/Oboe.h>
#include <memory>
#include <cstdint>

// All access, including close after a route change, belongs to the playback thread.
using Output = std::shared_ptr<oboe::AudioStream>;
extern "C" JNIEXPORT jlong JNICALL
Java_local_stream_Playback_openOutput(JNIEnv*, jobject) {
    oboe::AudioStreamBuilder builder;
    builder.setDirection(oboe::Direction::Output)
        ->setPerformanceMode(oboe::PerformanceMode::LowLatency)
        ->setUsage(oboe::Usage::Game)
        ->setFormat(oboe::AudioFormat::I16)
        ->setChannelCount(2)
        ->setSampleRate(48000);
    Output output;
    if (builder.openStream(output) != oboe::Result::OK) return 0;
    output->setBufferSizeInFrames(std::max(480, 2 * output->getFramesPerBurst()));
    return reinterpret_cast<jlong>(new Output(std::move(output)));
}

extern "C" JNIEXPORT jint JNICALL
Java_local_stream_Playback_writeOutput(JNIEnv* env, jobject, jlong handle, jbyteArray bytes,
                                         jint offsetFrames, jlong timeoutNs) {
    const auto length = env->GetArrayLength(bytes);
    if (!handle || length <= 0 || length % 4 || length > 23040 ||
        offsetFrames < 0 || offsetFrames >= length / 4 || timeoutNs <= 0 || timeoutNs > 5000000) return -1;
    auto& stream = *reinterpret_cast<Output*>(handle);
    if (stream->getState() == oboe::StreamState::Open &&
        stream->requestStart() != oboe::Result::OK) return -1;
    auto data = env->GetByteArrayElements(bytes, nullptr);
    if (!data) return -1;
    // Kotlin checks the generation and remaining deadline before every retry.
    auto result = stream->write(data + offsetFrames * 4, length / 4 - offsetFrames, timeoutNs);
    env->ReleaseByteArrayElements(bytes, data, JNI_ABORT);
    if (result) return result.value();
    // A full hardware buffer is not an output route failure.
    if (result.error() == oboe::Result::ErrorTimeout ||
        result.error() == oboe::Result::ErrorWouldBlock) return 0;
    return -1;
}

extern "C" JNIEXPORT void JNICALL
Java_local_stream_Playback_closeOutput(JNIEnv*, jobject, jlong handle) {
    std::unique_ptr<Output> stream(reinterpret_cast<Output*>(handle));
    if (stream) (*stream)->close();
}
