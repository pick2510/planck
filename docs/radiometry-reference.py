#!/usr/bin/env python3
"""Independent reference values for planck's radiometry tests (docs/radiometry.md, "Worked examples").

Written from the equations in docs/radiometry.md, not from planck's code, in plain Python (float64, no
dependencies). Run it to print the values the tests in crates/thermogram/tests/it/radiometry.rs compare with.
"""
from math import exp, log, sqrt

K = 273.15
C2 = 14387.77  # second radiation constant, um*K

# A long-wave fitted curve (the test fixture's constants): raw = R1 / (R2 * (exp(B / T) - F)) - O
R1, R2, B, F, O = 16716.381, 0.018422224, 1430.9, 1.0, -1351.0
# Atmosphere constants of the test fixture (X, alpha1, alpha2, beta1, beta2)
X, A1, A2, B1, B2 = 1.9, 0.006569, 0.01262, -0.002276, -0.00667


def w_curve(c):
    return R1 / (R2 * (exp(B / (c + K)) - F)) - O


def t_curve(s):
    return B / log(R1 / (R2 * (s + O)) + F) - K


def tau(d, rh, t_air):
    h = rh * exp(1.5587 + 0.06939 * t_air - 0.00027816 * t_air**2 + 0.00000068455 * t_air**3)
    return X * exp(-sqrt(d) * (A1 + B1 * sqrt(h))) + (1 - X) * exp(-sqrt(d) * (A2 + B2 * sqrt(h)))


def signal(w, t_obj, eps, t_refl, t_atm=20.0, tau_=1.0, win=1.0, t_win=20.0):
    """The measurement equation with an optional window halfway (each air path sqrt(tau))."""
    if win == 1.0:
        return eps * tau_ * w(t_obj) + (1 - eps) * tau_ * w(t_refl) + (1 - tau_) * w(t_atm)
    h = sqrt(tau_)
    at_window = h * (eps * w(t_obj) + (1 - eps) * w(t_refl)) + (1 - h) * w(t_atm)
    return h * (win * at_window + (1 - win) * w(t_win)) + (1 - h) * w(t_atm)


def object_celsius(w, t_of, s, eps, t_refl, t_atm=20.0, tau_=1.0, win=1.0, t_win=20.0):
    """Solves the measurement equation for the object, then inverts the calibration."""
    if win == 1.0:
        w_obj = (s - (1 - eps) * tau_ * w(t_refl) - (1 - tau_) * w(t_atm)) / (eps * tau_)
    else:
        h = sqrt(tau_)
        at_window = ((s - (1 - h) * w(t_atm)) / h - (1 - win) * w(t_win)) / win
        w_obj = ((at_window - (1 - h) * w(t_atm)) / h - (1 - eps) * w(t_refl)) / eps
    return t_of(w_obj)


# An InfraTec-style table (the test fixture's): raw values at black-body kelvin, linear in radiance at 12 um.
TABLE = [(16000.0, 232.0), (21000.0, 262.0), (25000.0, 282.0), (32000.0, 313.0), (47000.0, 373.0)]
LAMBDA = 12.0


def radiance(k):
    return 1.0 / (exp(C2 / (LAMBDA * k)) - 1.0)


def table_signal(raw):
    pts = [(r, radiance(k)) for r, k in TABLE]
    for (r0, l0), (r1, l1) in zip(pts, pts[1:]):
        if raw <= r1:
            return l0 + (l1 - l0) * (raw - r0) / (r1 - r0)
    raise ValueError("outside the table")


def table_raw(sig):
    pts = [(r, radiance(k)) for r, k in TABLE]
    for (r0, l0), (r1, l1) in zip(pts, pts[1:]):
        if sig <= l1:
            return r0 + (r1 - r0) * (sig - l0) / (l1 - l0)
    raise ValueError("outside the table")


def w_table(c):
    return radiance(c + K)


def t_table(s):
    return C2 / (LAMBDA * log(1.0 / s + 1.0)) - K


if __name__ == "__main__":
    fmt = lambda v: f"{v:.9g}"
    print("emissivity: raw of 60 C at eps 0.7, refl 20 C =", fmt(signal(w_curve, 60, 0.7, 20)))
    print("emissivity: object at raw 15000, eps 0.7, refl 20 C =", fmt(object_celsius(w_curve, t_curve, 15000, 0.7, 20)))
    for r in (-10.0, 80.0):
        print(f"reflected: raw of 60 C at eps 0.7, refl {r} C =", fmt(signal(w_curve, 60, 0.7, r)))
        print(f"reflected: object at raw 15000, eps 0.7, refl {r} C =", fmt(object_celsius(w_curve, t_curve, 15000, 0.7, r)))
    for d in (1.0, 10.0, 30.0, 100.0):
        print(f"tau at {d} m, RH 0.6, air 25 C =", fmt(tau(d, 0.6, 25.0)))
    t30 = tau(30.0, 0.6, 25.0)
    print("atmosphere: raw of 80 C, eps 0.95, refl 20, air 25, 30 m =", fmt(signal(w_curve, 80, 0.95, 20, 25, t30)))
    print("atmosphere: object at raw 15000 =", fmt(object_celsius(w_curve, t_curve, 15000, 0.95, 20, 25, t30)))
    print("window: raw of 80 C, as above with w 0.6 at 35 C =", fmt(signal(w_curve, 80, 0.95, 20, 25, t30, 0.6, 35)))
    print("window: object at raw 15000 =", fmt(object_celsius(w_curve, t_curve, 15000, 0.95, 20, 25, t30, 0.6, 35)))
    s = signal(w_table, 30, 0.9, 20)
    print("table: raw of 30 C at eps 0.9, refl 20 C =", fmt(table_raw(s)))
    print("table: object at raw 30000, eps 0.9, refl 20 C =", fmt(object_celsius(w_table, t_table, table_signal(30000), 0.9, 20)))
