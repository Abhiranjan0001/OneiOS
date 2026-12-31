#pragma once

// TSUtil's only use is an NSString path relative to OneiOS's rootless prefix.
#define JBROOT_PATH(path) [@"/var/jb" stringByAppendingPathComponent:(path)]
