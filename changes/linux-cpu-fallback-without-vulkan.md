Fixed

- On Linux, Automexia no longer crashes at startup on a machine without a working Vulkan 1.3 driver, such as many virtual machines, containers, remote desktops and older GPUs. It starts with the CPU renderer and says why on standard error.
- On a laptop whose preferred GPU is too old for Vulkan 1.3, Automexia now uses another GPU that can run it.
