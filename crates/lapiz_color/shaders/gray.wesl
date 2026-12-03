import package::xyz::Xyz;

public struct Gray {
    v: f32,
}

public fn gray_from_xyz(xyz: Xyz) -> Gray {
    return Gray(xyz.y);
}

public fn gray_into_xyz(gray: Gray) -> Xyz {
    return Xyz(gray.v, gray.v, gray.v);
}
