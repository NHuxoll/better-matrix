Pod::Spec.new do |s|
  s.name           = 'SystemNotifications'
  s.version        = '0.0.2'
  s.summary        = "The phone's own notification surfaces: CallKit rings, woken by PushKit."
  s.description    = s.summary
  s.license        = 'MIT'
  s.author         = 'Better Matrix contributors'
  s.homepage       = 'https://github.com/m43i/better-matrix'
  s.platforms      = { :ios => '17.0' }
  s.swift_version  = '5.9'
  s.source         = { git: 'https://github.com/m43i/better-matrix.git' }
  s.static_framework = true

  s.dependency 'ExpoModulesCore'
  s.dependency 'ExpoNotifications'

  s.frameworks = 'AVFoundation', 'CallKit', 'PushKit'
  s.source_files = '**/*.swift'
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
    'SWIFT_COMPILATION_MODE' => 'wholemodule'
  }
end
