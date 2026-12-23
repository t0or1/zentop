package io.github.t0or1.zentop;
interface IReader {
    void destroy() = 16777114;
    String sample(boolean listProcesses, boolean readSensors) = 1;
}
