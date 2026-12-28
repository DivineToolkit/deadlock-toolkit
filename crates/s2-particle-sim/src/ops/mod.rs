// Generated from the class files: cargo run -p s2-particle-sim --example gen-registry

use crate::op::ClassDef;

mod constraint {
    pub mod box_constraint;
    pub mod collide_with_self;
    pub mod constrain_distance;
    pub mod constrain_distance_to_path;
    pub mod constrain_distance_to_user_specified_path;
    pub mod planar_constraint;
    pub mod rope_spring;
    pub mod world_trace_constraint;
}

mod emitter {
    pub mod continuous_emitter;
    pub mod instantaneous_emitter;
    pub mod maintain_emitter;
    pub mod noise_emitter;
}

mod force {
    pub mod attract_to_control_point;
    pub mod curl_noise_force;
    pub mod external_game_impulse_force;
    pub mod external_wind_force;
    pub mod intra_particle_force;
    pub mod local_acceleration_force;
    pub mod per_particle_force;
    pub mod random_force;
    pub mod time_varying_force;
    pub mod turbulence_force;
    pub mod twist_around_axis;
}

mod initializer {
    pub mod age_noise;
    pub mod create_along_path;
    pub mod create_from_parent_particles;
    pub mod create_in_epitrochoid;
    pub mod create_on_grid;
    pub mod create_on_model;
    pub mod create_on_model_at_height;
    pub mod create_phyllotaxis;
    pub mod create_sequential_path;
    pub mod create_sequential_path_v2;
    pub mod create_spiral_sphere;
    pub mod create_within_box;
    pub mod create_within_cone;
    pub mod create_within_sphere_transform;
    pub mod creation_noise;
    pub mod distance_to_cp_init;
    pub mod distance_to_neighbor_cull;
    pub mod inherit_from_parent_particles;
    pub mod inherit_velocity;
    pub mod init_float;
    pub mod init_float_collection;
    pub mod init_from_cp_snapshot;
    pub mod init_from_parent_killed;
    pub mod init_skinned_position_from_cp_snapshot;
    pub mod init_vec;
    pub mod initial_repulsion_velocity;
    pub mod initial_velocity_noise;
    pub mod move_between_points;
    pub mod normal_align_to_cp;
    pub mod normal_offset;
    pub mod orient_2d_rel_to_cp;
    pub mod point_list;
    pub mod position_offset;
    pub mod position_place_on_ground;
    pub mod position_warp;
    pub mod position_warp_scalar;
    pub mod quantize_float;
    pub mod radius_from_cp_object;
    pub mod random_color;
    pub mod random_named_model_sequence;
    pub mod random_second_sequence;
    pub mod random_sequence;
    pub mod random_vector;
    pub mod random_yaw_flip;
    pub mod remap_initial_direction;
    pub mod remap_initial_transform_direction_to_rotation;
    pub mod remap_particle_count_to_scalar;
    pub mod remap_scalar_to_vector;
    pub mod remap_transform_orientation_to_rotations;
    pub mod remap_transform_to_vector;
    pub mod ring_wave;
    pub mod sequence_from_cp;
    pub mod sequence_life_time;
    pub mod set_attribute_to_scalar_expression;
    pub mod set_float_attribute_to_vector_expression;
    pub mod set_hitbox_to_closest;
    pub mod set_hitbox_to_model;
    pub mod set_vector_attribute_to_vector_expression;
    pub mod status_effect_citadel;
    pub mod velocity_from_cp;
    pub mod velocity_from_normal;
    pub mod velocity_radial_random;
    pub mod velocity_random;
}

mod operator {
    pub mod alpha_decay;
    pub mod basic_movement;
    pub mod calculate_vector_attribute;
    pub mod clamp_scalar;
    pub mod clamp_vector;
    pub mod color_interpolate;
    pub mod color_interpolate_random;
    pub mod controlpoint_light;
    pub mod cp_offset_to_percentage_between_cps;
    pub mod cycle_scalar;
    pub mod dampen_to_cp;
    pub mod decay;
    pub mod decay_maintain_count;
    pub mod decay_offscreen;
    pub mod distance_between_transforms;
    pub mod distance_cull;
    pub mod distance_to_transform;
    pub mod end_cap_decay;
    pub mod end_cap_timed_decay;
    pub mod end_cap_timed_freeze;
    pub mod fade_and_kill;
    pub mod fade_and_kill_for_tracers;
    pub mod fade_in;
    pub mod fade_in_simple;
    pub mod fade_out;
    pub mod fade_out_simple;
    pub mod inherit_from_parent_particles;
    pub mod inherit_from_parent_particles_v2;
    pub mod interpolate_radius;
    pub mod lag_compensation;
    pub mod lerp_end_cap_scalar;
    pub mod lerp_end_cap_vector;
    pub mod lerp_scalar;
    pub mod lerp_to_initial_position;
    pub mod lerp_vector;
    pub mod lock_points;
    pub mod lock_to_bone;
    pub mod lock_to_saved_sequential_path_v2;
    pub mod maintain_sequential_path;
    pub mod max_velocity;
    pub mod model_cull;
    pub mod move_to_hitbox;
    pub mod movement_maintain_offset;
    pub mod movement_place_on_ground;
    pub mod movement_rigid_attach_to_cp;
    pub mod movement_rotate_particle_around_axis;
    pub mod movement_skinned_position_from_cp_snapshot;
    pub mod noise;
    pub mod normal_lock;
    pub mod normalize_vector;
    pub mod orient_2d_rel_to_cp;
    pub mod orient_to_2d_direction;
    pub mod oscillate_scalar;
    pub mod oscillate_scalar_simple;
    pub mod oscillate_vector;
    pub mod oscillate_vector_simple;
    pub mod percentage_between_transforms;
    pub mod pin_particle_to_cp;
    pub mod plane_cull;
    pub mod point_vector_at_next_particle;
    pub mod position_lock;
    pub mod radius_decay;
    pub mod ramp_scalar_linear;
    pub mod ramp_scalar_linear_simple;
    pub mod ramp_scalar_spline;
    pub mod ramp_scalar_spline_simple;
    pub mod reinitialize_scalar_end_cap;
    pub mod remap_control_point_direction_to_vector;
    pub mod remap_control_point_orientation_to_rotation;
    pub mod remap_cp_to_scalar;
    pub mod remap_cp_to_vector;
    pub mod remap_cp_velocity_to_vector;
    pub mod remap_cross_product_of_two_vectors_to_vector;
    pub mod remap_direction_to_cp_to_vector;
    pub mod remap_distance_to_line_segment_to_scalar;
    pub mod remap_particle_count_on_scalar_end_cap;
    pub mod remap_scalar;
    pub mod remap_scalar_once_timed;
    pub mod remap_speed;
    pub mod remap_transform_orientation_to_rotations;
    pub mod remap_transform_orientation_to_yaw;
    pub mod remap_transform_to_velocity;
    pub mod remap_vector_component_to_scalar;
    pub mod remap_vector_to_rotations;
    pub mod remap_vectorto_cp;
    pub mod remap_velocity_to_vector;
    pub mod remap_visibility_scalar;
    pub mod restart_after_duration;
    pub mod rotate_vector;
    pub mod set_attribute_to_scalar_expression;
    pub mod set_child_control_points;
    pub mod set_control_points_to_model_particles;
    pub mod set_control_points_to_particle;
    pub mod set_cp_orientation_to_direction;
    pub mod set_cp_to_vector;
    pub mod set_float;
    pub mod set_float_attribute_to_vector_expression;
    pub mod set_float_collection;
    pub mod set_from_cp_snapshot;
    pub mod set_per_child_control_point;
    pub mod set_per_child_control_point_from_attribute;
    pub mod set_to_cp;
    pub mod set_user_event;
    pub mod set_vec;
    pub mod set_vector_attribute_to_vector_expression;
    pub mod snapshot_rigid_skin_to_bones;
    pub mod snapshot_skin_to_bones;
    pub mod spin;
    pub mod spin_update;
    pub mod spin_yaw;
    pub mod vector_noise;
    pub mod velocity_decay;
    pub mod velocity_matching_force;
}

mod preemission {
    pub mod choose_random_children_in_group;
    pub mod control_point_to_radial_screen_space;
    pub mod distance_between_cps_to_cp;
    pub mod enable_children_from_parent_particle_count;
    pub mod force_control_point_stub;
    pub mod hsv_shift_to_cp;
    pub mod lightning_snapshot_generator;
    pub mod play_end_cap_when_finished;
    pub mod remap_cp_to_cp;
    pub mod remap_speed_to_cp;
    pub mod repeated_trigger_child_group;
    pub mod selectively_enable_children;
    pub mod set_control_point_field_from_vector_expression;
    pub mod set_control_point_field_to_scalar_expression;
    pub mod set_control_point_orientation;
    pub mod set_control_point_orientation_to_cp_velocity;
    pub mod set_control_point_position_to_random_active_cp;
    pub mod set_control_point_positions;
    pub mod set_control_point_rotation;
    pub mod set_control_point_to_center;
    pub mod set_control_point_to_hmd;
    pub mod set_control_point_to_impact_point;
    pub mod set_control_point_to_player;
    pub mod set_control_point_to_vector_expression;
    pub mod set_cp_orientation_to_point_at_cp;
    pub mod set_parent_control_points_to_child_cp;
    pub mod set_random_control_point_position;
    pub mod set_single_control_point_position;
    pub mod stop_after_cp_duration;
}

mod renderer {
    pub mod client_physics;
    pub mod render_blobs;
    pub mod render_cables;
    pub mod render_deferred_light;
    pub mod render_light_beam;
    pub mod render_models;
    pub mod render_omni2_light;
    pub mod render_projected;
    pub mod render_ropes;
    pub mod render_screen_shake;
    pub mod render_screen_velocity_rotate;
    pub mod render_sound;
    pub mod render_sprites;
    pub mod render_standard_light;
    pub mod render_status_effect_citadel;
    pub mod render_trails;
}

/// Every class this crate runs.
#[rustfmt::skip]
pub static REGISTRY: &[&ClassDef] = &[
    &constraint::box_constraint::CLASS,
    &constraint::collide_with_self::CLASS,
    &constraint::constrain_distance::CLASS,
    &constraint::constrain_distance_to_path::CLASS,
    &constraint::constrain_distance_to_user_specified_path::CLASS,
    &constraint::planar_constraint::CLASS,
    &constraint::rope_spring::CLASS,
    &constraint::world_trace_constraint::CLASS,
    &emitter::continuous_emitter::CLASS,
    &emitter::instantaneous_emitter::CLASS,
    &emitter::maintain_emitter::CLASS,
    &emitter::noise_emitter::CLASS,
    &force::attract_to_control_point::CLASS,
    &force::curl_noise_force::CLASS,
    &force::external_game_impulse_force::CLASS,
    &force::external_wind_force::CLASS,
    &force::intra_particle_force::CLASS,
    &force::local_acceleration_force::CLASS,
    &force::per_particle_force::CLASS,
    &force::random_force::CLASS,
    &force::time_varying_force::CLASS,
    &force::turbulence_force::CLASS,
    &force::twist_around_axis::CLASS,
    &initializer::age_noise::CLASS,
    &initializer::create_along_path::CLASS,
    &initializer::create_from_parent_particles::CLASS,
    &initializer::create_in_epitrochoid::CLASS,
    &initializer::create_on_grid::CLASS,
    &initializer::create_on_model::CLASS,
    &initializer::create_on_model_at_height::CLASS,
    &initializer::create_phyllotaxis::CLASS,
    &initializer::create_sequential_path::CLASS,
    &initializer::create_sequential_path_v2::CLASS,
    &initializer::create_spiral_sphere::CLASS,
    &initializer::create_within_box::CLASS,
    &initializer::create_within_cone::CLASS,
    &initializer::create_within_sphere_transform::CLASS,
    &initializer::creation_noise::CLASS,
    &initializer::distance_to_cp_init::CLASS,
    &initializer::distance_to_neighbor_cull::CLASS,
    &initializer::inherit_from_parent_particles::CLASS,
    &initializer::inherit_velocity::CLASS,
    &initializer::init_float::CLASS,
    &initializer::init_float_collection::CLASS,
    &initializer::init_from_cp_snapshot::CLASS,
    &initializer::init_from_parent_killed::CLASS,
    &initializer::init_skinned_position_from_cp_snapshot::CLASS,
    &initializer::init_vec::CLASS,
    &initializer::initial_repulsion_velocity::CLASS,
    &initializer::initial_velocity_noise::CLASS,
    &initializer::move_between_points::CLASS,
    &initializer::normal_align_to_cp::CLASS,
    &initializer::normal_offset::CLASS,
    &initializer::orient_2d_rel_to_cp::CLASS,
    &initializer::point_list::CLASS,
    &initializer::position_offset::CLASS,
    &initializer::position_place_on_ground::CLASS,
    &initializer::position_warp::CLASS,
    &initializer::position_warp_scalar::CLASS,
    &initializer::quantize_float::CLASS,
    &initializer::radius_from_cp_object::CLASS,
    &initializer::random_color::CLASS,
    &initializer::random_named_model_sequence::CLASS,
    &initializer::random_second_sequence::CLASS,
    &initializer::random_sequence::CLASS,
    &initializer::random_vector::CLASS,
    &initializer::random_yaw_flip::CLASS,
    &initializer::remap_initial_direction::CLASS,
    &initializer::remap_initial_transform_direction_to_rotation::CLASS,
    &initializer::remap_particle_count_to_scalar::CLASS,
    &initializer::remap_scalar_to_vector::CLASS,
    &initializer::remap_transform_orientation_to_rotations::CLASS,
    &initializer::remap_transform_to_vector::CLASS,
    &initializer::ring_wave::CLASS,
    &initializer::sequence_from_cp::CLASS,
    &initializer::sequence_life_time::CLASS,
    &initializer::set_attribute_to_scalar_expression::CLASS,
    &initializer::set_float_attribute_to_vector_expression::CLASS,
    &initializer::set_hitbox_to_closest::CLASS,
    &initializer::set_hitbox_to_model::CLASS,
    &initializer::set_vector_attribute_to_vector_expression::CLASS,
    &initializer::status_effect_citadel::CLASS,
    &initializer::velocity_from_cp::CLASS,
    &initializer::velocity_from_normal::CLASS,
    &initializer::velocity_radial_random::CLASS,
    &initializer::velocity_random::CLASS,
    &operator::alpha_decay::CLASS,
    &operator::basic_movement::CLASS,
    &operator::calculate_vector_attribute::CLASS,
    &operator::clamp_scalar::CLASS,
    &operator::clamp_vector::CLASS,
    &operator::color_interpolate::CLASS,
    &operator::color_interpolate_random::CLASS,
    &operator::controlpoint_light::CLASS,
    &operator::cp_offset_to_percentage_between_cps::CLASS,
    &operator::cycle_scalar::CLASS,
    &operator::dampen_to_cp::CLASS,
    &operator::decay::CLASS,
    &operator::decay_maintain_count::CLASS,
    &operator::decay_offscreen::CLASS,
    &operator::distance_between_transforms::CLASS,
    &operator::distance_cull::CLASS,
    &operator::distance_to_transform::CLASS,
    &operator::end_cap_decay::CLASS,
    &operator::end_cap_timed_decay::CLASS,
    &operator::end_cap_timed_freeze::CLASS,
    &operator::fade_and_kill::CLASS,
    &operator::fade_and_kill_for_tracers::CLASS,
    &operator::fade_in::CLASS,
    &operator::fade_in_simple::CLASS,
    &operator::fade_out::CLASS,
    &operator::fade_out_simple::CLASS,
    &operator::inherit_from_parent_particles::CLASS,
    &operator::inherit_from_parent_particles_v2::CLASS,
    &operator::interpolate_radius::CLASS,
    &operator::lag_compensation::CLASS,
    &operator::lerp_end_cap_scalar::CLASS,
    &operator::lerp_end_cap_vector::CLASS,
    &operator::lerp_scalar::CLASS,
    &operator::lerp_to_initial_position::CLASS,
    &operator::lerp_vector::CLASS,
    &operator::lock_points::CLASS,
    &operator::lock_to_bone::CLASS,
    &operator::lock_to_saved_sequential_path_v2::CLASS,
    &operator::maintain_sequential_path::CLASS,
    &operator::max_velocity::CLASS,
    &operator::model_cull::CLASS,
    &operator::move_to_hitbox::CLASS,
    &operator::movement_maintain_offset::CLASS,
    &operator::movement_place_on_ground::CLASS,
    &operator::movement_rigid_attach_to_cp::CLASS,
    &operator::movement_rotate_particle_around_axis::CLASS,
    &operator::movement_skinned_position_from_cp_snapshot::CLASS,
    &operator::noise::CLASS,
    &operator::normal_lock::CLASS,
    &operator::normalize_vector::CLASS,
    &operator::orient_2d_rel_to_cp::CLASS,
    &operator::orient_to_2d_direction::CLASS,
    &operator::oscillate_scalar::CLASS,
    &operator::oscillate_scalar_simple::CLASS,
    &operator::oscillate_vector::CLASS,
    &operator::oscillate_vector_simple::CLASS,
    &operator::percentage_between_transforms::CLASS,
    &operator::pin_particle_to_cp::CLASS,
    &operator::plane_cull::CLASS,
    &operator::point_vector_at_next_particle::CLASS,
    &operator::position_lock::CLASS,
    &operator::radius_decay::CLASS,
    &operator::ramp_scalar_linear::CLASS,
    &operator::ramp_scalar_linear_simple::CLASS,
    &operator::ramp_scalar_spline::CLASS,
    &operator::ramp_scalar_spline_simple::CLASS,
    &operator::reinitialize_scalar_end_cap::CLASS,
    &operator::remap_control_point_direction_to_vector::CLASS,
    &operator::remap_control_point_orientation_to_rotation::CLASS,
    &operator::remap_cp_to_scalar::CLASS,
    &operator::remap_cp_to_vector::CLASS,
    &operator::remap_cp_velocity_to_vector::CLASS,
    &operator::remap_cross_product_of_two_vectors_to_vector::CLASS,
    &operator::remap_direction_to_cp_to_vector::CLASS,
    &operator::remap_distance_to_line_segment_to_scalar::CLASS,
    &operator::remap_particle_count_on_scalar_end_cap::CLASS,
    &operator::remap_scalar::CLASS,
    &operator::remap_scalar_once_timed::CLASS,
    &operator::remap_speed::CLASS,
    &operator::remap_transform_orientation_to_rotations::CLASS,
    &operator::remap_transform_orientation_to_yaw::CLASS,
    &operator::remap_transform_to_velocity::CLASS,
    &operator::remap_vector_component_to_scalar::CLASS,
    &operator::remap_vector_to_rotations::CLASS,
    &operator::remap_vectorto_cp::CLASS,
    &operator::remap_velocity_to_vector::CLASS,
    &operator::remap_visibility_scalar::CLASS,
    &operator::restart_after_duration::CLASS,
    &operator::rotate_vector::CLASS,
    &operator::set_attribute_to_scalar_expression::CLASS,
    &operator::set_child_control_points::CLASS,
    &operator::set_control_points_to_model_particles::CLASS,
    &operator::set_control_points_to_particle::CLASS,
    &operator::set_cp_orientation_to_direction::CLASS,
    &operator::set_cp_to_vector::CLASS,
    &operator::set_float::CLASS,
    &operator::set_float_attribute_to_vector_expression::CLASS,
    &operator::set_float_collection::CLASS,
    &operator::set_from_cp_snapshot::CLASS,
    &operator::set_per_child_control_point::CLASS,
    &operator::set_per_child_control_point_from_attribute::CLASS,
    &operator::set_to_cp::CLASS,
    &operator::set_user_event::CLASS,
    &operator::set_vec::CLASS,
    &operator::set_vector_attribute_to_vector_expression::CLASS,
    &operator::snapshot_rigid_skin_to_bones::CLASS,
    &operator::snapshot_skin_to_bones::CLASS,
    &operator::spin::CLASS,
    &operator::spin_update::CLASS,
    &operator::spin_yaw::CLASS,
    &operator::vector_noise::CLASS,
    &operator::velocity_decay::CLASS,
    &operator::velocity_matching_force::CLASS,
    &preemission::choose_random_children_in_group::CLASS,
    &preemission::control_point_to_radial_screen_space::CLASS,
    &preemission::distance_between_cps_to_cp::CLASS,
    &preemission::enable_children_from_parent_particle_count::CLASS,
    &preemission::force_control_point_stub::CLASS,
    &preemission::hsv_shift_to_cp::CLASS,
    &preemission::lightning_snapshot_generator::CLASS,
    &preemission::play_end_cap_when_finished::CLASS,
    &preemission::remap_cp_to_cp::CLASS,
    &preemission::remap_speed_to_cp::CLASS,
    &preemission::repeated_trigger_child_group::CLASS,
    &preemission::selectively_enable_children::CLASS,
    &preemission::set_control_point_field_from_vector_expression::CLASS,
    &preemission::set_control_point_field_to_scalar_expression::CLASS,
    &preemission::set_control_point_orientation::CLASS,
    &preemission::set_control_point_orientation_to_cp_velocity::CLASS,
    &preemission::set_control_point_position_to_random_active_cp::CLASS,
    &preemission::set_control_point_positions::CLASS,
    &preemission::set_control_point_rotation::CLASS,
    &preemission::set_control_point_to_center::CLASS,
    &preemission::set_control_point_to_hmd::CLASS,
    &preemission::set_control_point_to_impact_point::CLASS,
    &preemission::set_control_point_to_player::CLASS,
    &preemission::set_control_point_to_vector_expression::CLASS,
    &preemission::set_cp_orientation_to_point_at_cp::CLASS,
    &preemission::set_parent_control_points_to_child_cp::CLASS,
    &preemission::set_random_control_point_position::CLASS,
    &preemission::set_single_control_point_position::CLASS,
    &preemission::stop_after_cp_duration::CLASS,
    &renderer::client_physics::CLASS,
    &renderer::render_blobs::CLASS,
    &renderer::render_cables::CLASS,
    &renderer::render_deferred_light::CLASS,
    &renderer::render_light_beam::CLASS,
    &renderer::render_models::CLASS,
    &renderer::render_omni2_light::CLASS,
    &renderer::render_projected::CLASS,
    &renderer::render_ropes::CLASS,
    &renderer::render_screen_shake::CLASS,
    &renderer::render_screen_velocity_rotate::CLASS,
    &renderer::render_sound::CLASS,
    &renderer::render_sprites::CLASS,
    &renderer::render_standard_light::CLASS,
    &renderer::render_status_effect_citadel::CLASS,
    &renderer::render_trails::CLASS,
];
