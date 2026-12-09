/* [Dimensions] */
// Outer wall thickness in mm
wall_thickness = 2.4; // [1.0:0.2:10.0]
box_size = [40, 30, 20];

/* [Features] */
// Corner profile style
corner_style = 0; // [0:Square, 1:Notched]
hollow = true;
badge_label = "PNP"; // 16

/* [Hidden] */
internal_clearance = 0.2;

/* [Global] */
// Uniform Z height multiplier
height_scale = 1.0;

module build_box(sz, wall) {
    // Nested assignments must not leak into Customizer inspection.
    wall_thickness = 99.0;
    nested_helper_var = 123;
    inner_x = sz[0] - 2 * wall;
    inner_y = sz[1] - 2 * wall;
    h = sz[2] * height_scale;
    if (hollow && inner_x > 0 && inner_y > 0) {
        inside_if_var = 7;
        difference() {
            cube([sz[0], sz[1], h]);
            translate([wall, wall, wall])
                cube([inner_x, inner_y, h]);
            if (corner_style == 1) {
                translate([-1, -1, h - 4])
                    cube([6, 6, 5]);
            }
        }
    } else {
        cube([sz[0], sz[1], h]);
    }
}

build_box(box_size, wall_thickness);
