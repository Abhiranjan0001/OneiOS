// SPDX-License-Identifier: MIT
//! The parcels of the AIDL `android.frameworks.sensorservice.ISensorManager/default` stand-in's gyroscope.
//!
//! In a takeover session `system_server` is stopped, so nothing serves the framework's sensor service and the stand-in
//! (`ffi::stand_in_sensor_manager`) answers it. Exynos vendor camera HALs that ship `libIRTA.so` (Galaxy S24 Exynos
//! SM-S921B, Exynos 2400) open a gyroscope for their AWB task through `libexynos_sensor_interface.so` →
//! `ASensorManager` → `libsensorndkbridge.so` → this service, and abort the provider on the first capture request
//! (`[CreateGyro] g_gyroLibHandle->Enable() failed`) when there is none. For them the stand-in lists one gyroscope,
//! hands out an `IEventQueue` that accepts `enableSensor` / `disableSensor`, and sends still (all-zero) readings to the
//! queue's callback at the asked rate.
//!
//! Layouts are the NDK AIDL back end's (see the parent module): frameworks/hardware/interfaces/sensorservice/aidl
//! (`ISensorManager`, `IEventQueue`, `IEventQueueCallback`, V1) and hardware/interfaces/sensors/aidl (`SensorInfo`,
//! `Event`). `libsensorndkbridge` matches `getDefaultSensor`'s answer against `getSensorList`'s field by field, so
//! both are written by [`put_gyroscope`].
// On a host only the tests use it (`ffi`, its user, is Android's).
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use super::{put_begin, put_end, Parcel};
use std::time::Duration;

pub const SENSOR_MANAGER: &str = "android.frameworks.sensorservice.ISensorManager";
pub const EVENT_QUEUE: &str = "android.frameworks.sensorservice.IEventQueue";
pub const EVENT_QUEUE_CALLBACK: &str = "android.frameworks.sensorservice.IEventQueueCallback";

/// The vendor library whose AWB task needs a gyroscope: its presence turns the stand-in's gyroscope on.
pub const IRTA_LIBRARY: &str = "/vendor/lib64/libIRTA.so";

/// `ISensorManager` methods, by their place in the interface (transaction = FIRST_CALL_TRANSACTION + place).
pub const SM_CREATE_ASHMEM_DIRECT_CHANNEL: u32 = 0;
pub const SM_CREATE_EVENT_QUEUE: u32 = 1;
pub const SM_CREATE_GRALLOC_DIRECT_CHANNEL: u32 = 2;
pub const SM_GET_DEFAULT_SENSOR: u32 = 3;
pub const SM_GET_SENSOR_LIST: u32 = 4;
/// `IEventQueue` methods.
pub const EQ_DISABLE_SENSOR: u32 = 0;
pub const EQ_ENABLE_SENSOR: u32 = 1;
/// `oneway IEventQueueCallback::onEvent(in Event event)`.
pub const CB_ON_EVENT: u32 = 0;

/// `ISensorManager::RESULT_*` (service-specific errors).
pub const RESULT_NOT_EXIST: i32 = 1;
pub const RESULT_NO_MEMORY: i32 = 2;
pub const RESULT_BAD_VALUE: i32 = 5;

/// `android.hardware.sensors.SensorType.GYROSCOPE`.
pub const SENSOR_TYPE_GYROSCOPE: i32 = 4;
/// The stand-in gyroscope's handle (any value: the HAL gets it from the list).
pub const GYRO_HANDLE: i32 = 0x0001_0004;
pub const GYRO_NAME: &str = "OneiOS stand-in gyroscope";
pub const GYRO_VENDOR: &str = "OneiOS";
pub const GYRO_TYPE_STRING: &str = "android.sensor.gyroscope";
/// rad/s: ±2000 dps, a phone gyroscope's usual range.
pub const GYRO_MAX_RANGE: f32 = 34.906_6;
pub const GYRO_RESOLUTION: f32 = 0.001_065_3;
/// mA.
pub const GYRO_POWER_MA: f32 = 0.5;
/// 400 Hz at most, 5 Hz at least (`SensorInfo.minDelayUs` / `maxDelayUs`).
pub const GYRO_MIN_DELAY_US: i32 = 2_500;
pub const GYRO_MAX_DELAY_US: i32 = 200_000;
/// `SENSOR_FLAG_BITS_CONTINUOUS_MODE`, not a wake-up sensor.
pub const GYRO_FLAGS: i32 = 0;

/// `Event.EventPayload`'s `vec3` (union tag 0) and `SensorStatus.ACCURACY_HIGH` (a byte enum, an int32 on the wire).
pub const PAYLOAD_VEC3: i32 = 0;
pub const SENSOR_STATUS_ACCURACY_HIGH: i32 = 3;

/// The stand-in sends no faster than 200 Hz, whatever is asked: the readings are all zero anyway.
pub const EVENT_MIN_PERIOD_US: i32 = 5_000;

fn put_f32(p: &mut impl Parcel, v: f32) {
    // AParcel_writeFloat writes the float's four bytes, as an int32 of the same bits.
    p.write_i32(v.to_bits() as i32);
}

/// `android.hardware.sensors.SensorInfo` of the stand-in gyroscope (a parcelable: 1, its size, the fields).
pub fn put_gyroscope(p: &mut impl Parcel) {
    let start = put_begin(p);
    p.write_i32(GYRO_HANDLE); // sensorHandle
    p.write_string(GYRO_NAME); // name
    p.write_string(GYRO_VENDOR); // vendor
    p.write_i32(1); // version
    p.write_i32(SENSOR_TYPE_GYROSCOPE); // type
    p.write_string(GYRO_TYPE_STRING); // typeAsString
    put_f32(p, GYRO_MAX_RANGE); // maxRange
    put_f32(p, GYRO_RESOLUTION); // resolution
    put_f32(p, GYRO_POWER_MA); // power
    p.write_i32(GYRO_MIN_DELAY_US); // minDelayUs
    p.write_i32(0); // fifoReservedEventCount
    p.write_i32(0); // fifoMaxEventCount
    p.write_string(""); // requiredPermission
    p.write_i32(GYRO_MAX_DELAY_US); // maxDelayUs
    p.write_i32(GYRO_FLAGS); // flags
    put_end(p, start);
}

/// `SensorInfo[] getSensorList()`'s value: the gyroscope alone.
pub fn put_sensor_list(p: &mut impl Parcel) {
    p.write_i32(1);
    put_gyroscope(p);
}

/// `android.hardware.sensors.Event` of the gyroscope at rest: `timestamp` (CLOCK_BOOTTIME ns), the handle, the type,
/// and the `vec3` payload (0, 0, 0 rad/s, accuracy high).
pub fn put_gyro_event(p: &mut impl Parcel, timestamp_ns: i64) {
    let start = put_begin(p);
    p.write_i64(timestamp_ns);
    p.write_i32(GYRO_HANDLE);
    p.write_i32(SENSOR_TYPE_GYROSCOPE);
    p.write_i32(1); // the union, not null
    p.write_i32(PAYLOAD_VEC3);
    let vec3 = put_begin(p);
    for _ in 0..3 {
        put_f32(p, 0.0);
    }
    p.write_i32(SENSOR_STATUS_ACCURACY_HIGH);
    put_end(p, vec3);
    put_end(p, start);
}

/// `IEventQueue::enableSensor(int sensorHandle, int samplingPeriodUs, long maxBatchReportLatencyUs)`'s arguments.
pub fn read_enable(p: &mut impl Parcel) -> Option<(i32, i32, i64)> {
    Some((p.read_i32()?, p.read_i32()?, p.read_i64()?))
}

/// How often the stand-in sends a reading for an asked sampling period (0 or less: as fast as it sends).
pub fn event_period(sampling_us: i32) -> Duration {
    let us = sampling_us.clamp(EVENT_MIN_PERIOD_US, GYRO_MAX_DELAY_US);
    Duration::from_micros(us as u64)
}
