# libwebrtc finds its Java classes by name from native code; the bridge's JNI entry points are
# found by their class's name too.
# All of libwebrtc's Java half: webrtc and jni_zero (its JNI registration), found from native code.
-keep class livekit.org.** { *; }
-keep class chat.bettermatrix.callmedia.CallMediaNative { *; }
# jni_zero's generated JniZeroJni isn't shipped in the prebuilt jar; only setJniClassLoader, which
# nothing calls, refers to it.
-dontwarn livekit.org.jni_zero.JniZeroJni
