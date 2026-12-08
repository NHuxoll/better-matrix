# Release builds minify the app (R8). The bridge's JNI entry points (cpp-adapter.cpp) are found
# by their class and method names from native code; keep the module's classes as they are.
-keep class chat.bettermatrix.matrixnative.** { *; }
