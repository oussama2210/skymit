Pod::Spec.new do |s|
  s.name           = 'SkymittAgent'
  s.version        = '0.2.0'
  s.summary        = 'The part of Skymitt that hears, decides and acts'
  s.license        = 'MIT'
  s.author         = 'Skymitt'
  s.homepage       = 'https://github.com/oussama2210/skymit'
  s.platforms      = { :ios => '16.4' }
  s.swift_version  = '5.9'
  s.source         = { :git => 'https://github.com/oussama2210/skymit.git' }
  s.static_framework = true

  s.dependency 'ExpoModulesCore'

  s.source_files = '{Core,Safety,App}/**/*.swift'
  s.resource_bundles = { 'SkymittShared' => ['../../../shared/words.json'] }
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES' }
end
