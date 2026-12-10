// Pure 2D badge profile requiring explicit --scad-extrude-height to become 3D.
difference() {
    square([40, 20], center = true);
    translate([-12, 0])
        circle(r = 4, $fn = 24);
}
