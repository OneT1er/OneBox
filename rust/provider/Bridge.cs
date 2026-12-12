using System;
using System.Runtime.InteropServices;
using LibreHardwareMonitor.Hardware;

namespace OneBox.Lhm;

// Only the managed library boundary lives here. The caller owns the sensor
// list, subscription, filtering, display keys, sampling interval and protocol.
public static unsafe class Bridge
{
    static Computer computer;
    [UnmanagedCallersOnly]
    public static int Poll(int action, void* context,
        delegate* unmanaged<void*, char*, char*, char*, char*, float, void> emit)
    {
        try
        {
            if (action == 0) return typeof(Computer).Assembly.GetName().Version.Major;
            if (action == 2) { computer?.Close(); computer = null; return 0; }
            if (action != 1 || emit == null) return -1;
            if (computer == null)
            {
                computer = new Computer {
                    IsCpuEnabled = true, IsGpuEnabled = true, IsMotherboardEnabled = true,
                    IsMemoryEnabled = true, IsStorageEnabled = true
                };
                computer.Open();
            }
            foreach (var hardware in computer.Hardware) Visit(hardware, context, emit);
            return 0;
        }
        catch (Exception e) { Console.Error.WriteLine(e.Message); return -1; }
    }

    static void Visit(IHardware hardware, void* context,
        delegate* unmanaged<void*, char*, char*, char*, char*, float, void> emit)
    {
        hardware.Update();
        fixed (char* kind = hardware.HardwareType.ToString(), name = hardware.Name)
        foreach (var sensor in hardware.Sensors)
        {
            if (sensor.ValuesTimeWindow != TimeSpan.Zero) sensor.ValuesTimeWindow = TimeSpan.Zero;
            fixed (char* type = sensor.SensorType.ToString(), label = sensor.Name)
                emit(context, kind, name, type, label, sensor.Value ?? float.NaN);
        }
        foreach (var child in hardware.SubHardware) Visit(child, context, emit);
    }
}
